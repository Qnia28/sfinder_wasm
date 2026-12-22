import {
  bytesFor,
  MAX_WASM_QUEUE_LENGTH,
  PIECE_CODE,
  queueBits,
  RUST_PIECE_ORDER,
  U32_MAX,
  wasmU32,
} from './pc-wasm-abi.mjs';
import { retryableLoader } from './promise-utils.mjs';

export class CongruentLimitError extends Error {
  constructor(limit, unit = 'accepted-solutions') {
    super(`congruent tiling limit ${limit} exceeded (${unit})`);
    this.name = 'CongruentLimitError';
    this.limit = limit;
    this.unit = unit;
    this.exhausted = true;
  }
}

export function validateCongruentLimit(limit) {
  if (!Number.isInteger(limit) || limit < 1 || limit >= U32_MAX) {
    throw new RangeError('maxSolutions must be an integer in 1..4294967294');
  }
  return limit;
}

const CODE_PIECE = [...RUST_PIECE_ORDER];
// All wrappers of one WASM instance share its staging lifetime.
const sessions = new WeakMap();

function sessionFor(exports) {
  let state = sessions.get(exports);
  if (!state) {
    state = { depth: 0, staged: null };
    sessions.set(exports, state)
  }
  return state
}

function queueValue(entry) {
  return typeof entry === 'string' ? entry : entry.queue
}

function hasLongBatchQueues(queues) {
  return queues.some(entry => queueValue(entry).length > MAX_WASM_QUEUE_LENGTH)
}

export function batchQueuePrefixes(queues, length) {
  return queues.map(entry => queueValue(entry).slice(0, length))
}

function uniqueQueues(queues) {
  const values = queues.map(queueValue),
    unique = [],
    ids = new Map(),
    remap = new Uint32Array(values.length);
  for (let i = 0; i < values.length; i++) {
    let id = ids.get(values[i]);
    if (id === undefined) {
      id = unique.length;
      ids.set(values[i], id);
      unique.push(values[i])
    }
    remap[i] = id;
  }
  return { values, unique, remap, handle: 0n };
}

function readCoveredIndices(e, { unique, remap }) {
  const length = unique.length;
  if (!length) return new Uint32Array();
  const hits = e.batch_engine_covered_count();
  let mask;
  if (hits * 4 < length) {
    const ptr = wasmU32(e.batch_engine_covered_indices_ptr());
    const ids = new Uint32Array(e.memory.buffer, ptr, hits);
    // WASM emits ascending indices, already in case order without duplicates.
    if (length === remap.length) return ids.slice();
    mask = new Uint8Array(length);
    for (let i = 0; i < hits; i++) mask[ids[i]] = 1;
  } else {
    const ptr = wasmU32(e.batch_engine_covered_ptr());
    mask = new Uint8Array(e.memory.buffer, ptr, length);
  }
  const indices = new Uint32Array(hits + (remap.length - length));
  let count = 0;
  for (let i = 0; i < remap.length; i++) {
    if (mask[remap[i]]) indices[count++] = i;
  }
  return count === indices.length ? indices : indices.subarray(0, count);
}

function coverageResult(variants, coveredIndices, length) {
  let covered;
  return {
    variants,
    coveredIndices,
    get covered() {
      if (!covered) {
        covered = new Array(length).fill(false);
        for (const index of coveredIndices) covered[index] = true;
      }
      return covered;
    },
  };
}

const MODE_CODE = {
  normal: 0,
  tetris: 1,
  'tetris-end': 2,
  '1l': 3,
  '1l-or-pc': 4,
  '2l': 5,
  '2l-or-pc': 6,
  '3l': 7,
  '3l-or-pc': 8,
  '4l': 9,
  '4l-or-pc': 10,
  tsm: 11,
  tss: 12,
  tsd: 13,
  tst: 14,
  b2b: 15
};

export const loadBatchWasm = retryableLoader(async () => {
  const wasm = await bytesFor(new URL('../wasm/batch_wasm.wasm', import.meta.url));
  const { instance } = await WebAssembly.instantiate(wasm, {});
  return instance.exports
});

export class BatchReachability {
  constructor(exports, height = 4, physics = 'jstris') {
    this.e = exports;
    this.height = height;
    this.physics = physics === 'tetrio' ? 1 : 0
  }

  withSession(callback) {
    const state = sessionFor(this.e);
    state.depth++;
    this.e.batch_session_begin();
    try {
      return callback()
    } finally {
      this.e.batch_session_end();
      if (--state.depth === 0) state.staged = null
    }
  }

  #stage(queues, prefixLength, projectLongQueues) {
    const state = sessionFor(this.e);
    let staged = state.depth ? state.staged : null;
    // Only coverTargets owns a stable case list and projection for the whole
    // traversal. Direct callers can edit the same array between session calls.
    const sameTraversal = projectLongQueues && staged?.source === queues &&
      staged.projectLongQueues === projectLongQueues;
    if (!sameTraversal) {
      const source = queues;
      if (prefixLength !== undefined && hasLongBatchQueues(queues)) {
        queues = projectLongQueues ? projectLongQueues() : batchQueuePrefixes(queues, prefixLength);
      }
      if (!staged || staged.values.length !== queues.length ||
          !queues.every((q, i) => queueValue(q) === staged.values[i])) {
        staged = uniqueQueues(queues);
      }
      staged.source = source;
      staged.projectLongQueues = projectLongQueues;
    }
    const reusable =
      state.depth && staged.handle !== 0n && this.e.batch_engine_reset_with_queues(staged.handle) === 1;
    if (!reusable) {
      this.e.batch_engine_reset();
      for (const queue of staged.unique)
        if (this.e.batch_engine_add_queue(queueBits(queue, 'batch queue'), queue.length) !== 1)
          throw new Error('batch engine rejected queue');
      staged.handle = this.e.batch_engine_queue_handle();
    }
    if (state.depth) state.staged = staged;
    return staged;
  }

  placeExact(board, piece, cells) {
    const p = PIECE_CODE[piece];
    if (p === undefined) throw new Error(`bad piece ${piece}`);
    const v = this.e.batch_place_exact(board, p, cells, this.height, this.physics);
    if (v === 0n) return null;
    return v & ((1n << 63n) - 1n)
  }

  tSpinKind(board, cells) {
    return wasmU32(this.e.batch_tspin_kind(board, cells, this.height, this.physics))
  }

  supportsCoverTarget(operationCount) {
    return this.height <= 6 && operationCount <= 15;
  }

  #run({
    base = 0n,
    operations,
    queues = [],
    mode = 'normal',
    useHold = true,
    coverageOnly = false,
    projectLongQueues
  }) {
    if (!this.supportsCoverTarget(operations.length)) return null;
    const modeCode = MODE_CODE[mode];
    if (modeCode === undefined) throw new Error(`unsupported batch engine mode '${mode}'`);
    const staged = this.#stage(queues, operations.length + (useHold ? 1 : 0), projectLongQueues);
    for (const op of operations) {
      const p = PIECE_CODE[op.piece];
      if (p === undefined || this.e.batch_engine_add_operation(p, op.mask) !== 1)
        throw new Error('batch engine rejected operation set')
    }
    const count = wasmU32(
      coverageOnly
        ? this.e.batch_engine_run_coverage(base, this.height, this.physics, modeCode, useHold ? 1 : 0)
        : this.e.batch_engine_run(base, this.height, this.physics, modeCode, useHold ? 1 : 0)
    );
    if (count === U32_MAX) throw new Error('batch engine failed');
    const variants = coverageOnly || !count ? [] : this.#readVariants(operations, count);
    return coverageResult(variants, readCoveredIndices(this.e, staged), staged.remap.length);
  }

  #readVariants(operations, count) {
    const ptr = wasmU32(this.e.batch_engine_variants_ptr());
    const packed = new Uint32Array(this.e.memory.buffer, ptr, count * 6).slice();
    const variants = [],
      wideClears = operations.length > 10;
    const u64 = (lo, hi) => BigInt(lo) | (BigInt(hi) << 32n);
    for (let vi = 0; vi < count; vi++) {
      const offset = vi * 6;
      const ids = u64(packed[offset], packed[offset + 1]);
      const clears = wideClears ? u64(packed[offset + 2], packed[offset + 3]) : packed[offset + 2];
      const tspins = packed[offset + 4],
        pcMask = packed[offset + 5];
      let order = '';
      const trace = [];
      for (let i = 0; i < operations.length; i++) {
        const id = Number((ids >> BigInt(i * 4)) & 15n),
          op = operations[id],
          clearLines = wideClears ? Number((clears >> BigInt(i * 3)) & 7n) : (clears >>> (i * 3)) & 7,
          tSpinKind = (tspins >>> (i * 2)) & 3;
        order += op.piece;
        trace.push({
          id,
          piece: op.piece,
          mask: op.mask,
          clearLines,
          pcAfter: !!(pcMask & (1 << i)),
          tSpinKind
        });
      }
      variants.push({ order, trace });
    }
    return variants;
  }

  buildVariants({ base = 0n, operations, mode = 'normal' }) {
    return this.#run({ base, operations, mode })?.variants ?? null
  }

  coverTarget({
    base = 0n,
    operations,
    cases,
    mode = 'normal',
    useHold = true,
    coverageOnly = false,
    projectLongQueues
  }) {
    return this.#run({
      base,
      operations,
      queues: cases,
      mode,
      useHold,
      coverageOnly,
      projectLongQueues
    })
  }

  congruent(args) {
    return this.withSession(() => this.#congruent(args))
  }

  #congruent({
    base = 0n,
    fill = 0n,
    queues = [],
    useHold = true,
    maxSolutions = 20000,
    projectLongQueues
  }) {
    validateCongruentLimit(maxSolutions);
    let packedMaxCounts = 0;
    if (hasLongBatchQueues(queues)) {
      const projection = projectLongQueues?.();
      if (!projection) return null;
      queues = projection.prefixes;
      packedMaxCounts = projection.packedMaxCounts;
    }
    this.#stage(queues);
    const count = wasmU32(
      this.e.batch_congruent_run(
        base,
        fill,
        this.height,
        this.physics,
        useHold ? 1 : 0,
        maxSolutions,
        packedMaxCounts
      )
    );
    if (count === U32_MAX) throw new CongruentLimitError(maxSolutions);
    const ptr = wasmU32(this.e.batch_congruent_words_ptr());
    const words = new Uint32Array(
      this.e.memory.buffer,
      ptr,
      wasmU32(this.e.batch_engine_bulk_word_count())
    ).slice();
    let offset = 0;
    const out = [];
    const next64 = () => {
      const value = BigInt(words[offset]) | (BigInt(words[offset + 1]) << 32n);
      offset += 2;
      return value
    };
    for (let si = 0; si < count; si++) {
      const n = words[offset++],
        qn = words[offset++],
        operations = [],
        orders = [];
      for (let oi = 0; oi < n; oi++) {
        const piece = CODE_PIECE[words[offset++]];
        operations.push({ piece, mask: next64() })
      }
      for (let i = 0; i < qn; i++) {
        const packed = next64();
        let order = '';
        for (let j = 0; j < n; j++) order += CODE_PIECE[Number((packed >> BigInt(j * 3)) & 7n)];
        orders.push(order)
      }
      out.push({ operations, orders });
    }
    if (offset !== words.length) throw new Error('invalid congruent bulk result');
    return out;
  }
}
