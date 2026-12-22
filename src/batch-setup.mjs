import { decodeSourceFumen } from "./pc-input.mjs";
import { BatchReachability, batchQueuePrefixes, loadBatchWasm, validateCongruentLimit } from "./batch-wasm-backend.mjs";
import { aggregateMasks, tilingKey } from "./batch-geometry.mjs";
import { decodedCoverTargets } from "./batch-targets.mjs";
import { PIECE_CODE, RUST_PIECE_ORDER, solutionKey } from "./pc-wasm-abi.mjs";
import { createWasmSolver } from "./pc-wasm-backend.mjs";

export function validateMirror(value = false) {
  if (typeof value !== 'boolean') throw new RangeError("option 'mirror' must be a boolean in 4.0 (use true/false instead of 'yes'/'no')");
  return value;
}

export function solutionFromOps(operations, comment = "") {
  const masksByPiece = aggregateMasks(operations);
  const masks = [...RUST_PIECE_ORDER].map((piece) => masksByPiece[piece] ?? 0n);
  return { masks, key: solutionKey(masks), comment };
}

export function decodedTargets(sourceFumen, height) {
  return decodedCoverTargets(decodeSourceFumen(sourceFumen), height);
}

export async function batchReachability(height, physics) {
  const exports = await loadBatchWasm();
  return new BatchReachability(exports, height, physics);
}

export async function loadReachabilityByHeight(targets, defaultHeight, physics = "jstris") {
  const byHeight = new Map();
  for (const height of new Set(targets.map((target) => target._batchHeight ?? defaultHeight))) {
    byHeight.set(height, await batchReachability(height, physics));
  }
  const defaultReachability = byHeight.get(defaultHeight) ?? byHeight.values().next().value;
  return { reachability: defaultReachability, reachabilityByHeight: byHeight };
}

export async function pcSolver(height) {
  return createWasmSolver(height);
}

function popcountBigInt(value) {
  let count = 0;
  for (; value; value &= value - 1n) count += 1;
  return count;
}

function packedMaxPieceCounts(queues) {
  const counts = new Uint32Array(RUST_PIECE_ORDER.length);
  const maxima = new Uint32Array(counts.length);
  for (const queue of queues) {
    counts.fill(0);
    for (const piece of queue) counts[PIECE_CODE[piece]]++;
    for (let i = 0; i < counts.length; i++) maxima[i] = Math.max(maxima[i], counts[i]);
  }
  let packed = 0;
  for (let i = 0; i < maxima.length; i++) packed |= Math.min(maxima[i], 15) << (i * 4);
  return packed;
}

export function createCongruentQueuePrefixes(queues) {
  const byLength = new Map();
  let packedMaxCounts;
  return length => {
    let entry = byLength.get(length);
    if (!entry) {
      packedMaxCounts ??= packedMaxPieceCounts(queues);
      entry = { prefixes: [...new Set(batchQueuePrefixes(queues, length))], packedMaxCounts };
      byLength.set(length, entry);
    }
    return entry;
  };
}

// Batch fills have at most 6 rows (15 pieces), which the Rust engine always handles.
export function findCongruentSolutions({
  base,
  fill,
  queues,
  reachability,
  useHold = true,
  maxSolutions = 20000,
  getQueuePrefixes,
}) {
  validateCongruentLimit(maxSolutions);
  const pieceCount = popcountBigInt(fill) / 4;
  const solutions = reachability.congruent({
    base, fill, queues, useHold, maxSolutions,
    projectLongQueues() {
      const length = Math.floor(pieceCount) + (useHold ? 1 : 0);
      return (getQueuePrefixes ?? createCongruentQueuePrefixes(queues))(length);
    },
  });
  return solutions.map(({ operations, orders }) => {
    const preferred = orders.includes("ZIS") ? "ZIS" : [...orders].sort().at(-1);
    return {
      operations,
      masks: aggregateMasks(operations),
      orders,
      comment: preferred,
      key: tilingKey(operations),
    };
  });
}
