import {
  coverageUniverse, packCoverageRows, packNumericIdRows, packNumericQualityRows,
  withWasmU32Buffers, allocateWasmU32Buffers, numericPacked,
} from "./cover-matrix.mjs";
import { assertQualityProvider, U32_MAX, wasmU32 } from "./pc-wasm-abi.mjs";

const fixedCountInput = Symbol('fixed-count-input');

// Bits of solver_cover_quality_at_size. Product WASM rejects the last two (research only).
export const COVER_FLAGS = Object.freeze({
  INTEGRATED: 1 << 0,
  DOMINANCE: 1 << 1,
  ANY_TIE: 1 << 2,
  RECORD_PROVEN_PREFIX: 1 << 3,
  PARTITIONED: 1 << 4,
});

function hasCoverExport(solver, fn) {
  return Boolean(fn && solver.e.wasm_alloc_u32 && solver.e.wasm_dealloc_u32);
}

// The callback must copy every result out of the solver before its result vectors are released.
function withCoverBuffers(solver, arrays, callback) {
  return withWasmU32Buffers(solver, arrays, (pointers) => {
    try {
      return callback(pointers);
    } finally {
      solver.e.solver_release_scratch(solver.ptr);
    }
  });
}

function searchedStates(solver) {
  return Number(solver.e.solver_cover_searched_states?.(solver.ptr) ?? 0n);
}

function readSelectedIds(solver, count, solutionCount, errorMessage) {
  const selectedIds = new Array(count);
  for (let index = 0; index < count; index += 1) {
    const id = wasmU32(solver.e.solver_cover_selected(solver.ptr, index));
    if (errorMessage && id >= solutionCount) throw new Error(errorMessage);
    selectedIds[index] = id;
  }
  return selectedIds;
}

function readQualityVector(solver) {
  const count = wasmU32(solver.e.solver_cover_quality_len(solver.ptr));
  const qualityVector = [];
  for (let index = 0; index < count; index += 1) {
    qualityVector.push(wasmU32(solver.e.solver_cover_quality(solver.ptr, index)));
  }
  return qualityVector;
}

function readSelectedKeys(solver, count, keys, errorMessage) {
  const selected = [];
  for (let index = 0; index < count; index += 1) {
    const id = wasmU32(solver.e.solver_cover_selected(solver.ptr, index));
    if (id >= keys.length) throw new Error(errorMessage);
    selected.push(keys[id]);
  }
  return selected;
}

function assertPackedMatrix(matrix, { requireQualities = false } = {}) {
  if (!matrix || !(matrix.offsets instanceof Uint32Array) || !(matrix.ids instanceof Uint32Array)
      || (requireQualities && !(matrix.qualities instanceof Uint32Array))) {
    throw new TypeError("packed cover matrix requires Uint32Array buffers");
  }
  if (matrix.offsets.length === 0) throw new RangeError("packed cover matrix offsets cannot be empty");
  const caseCount = matrix.offsets.length - 1;
  const entryCount = matrix.ids.length;
  if ((matrix.caseCount !== undefined && matrix.caseCount !== caseCount)
      || (matrix.entryCount !== undefined && matrix.entryCount !== entryCount)
      || (requireQualities && matrix.qualities.length !== entryCount)) {
    throw new RangeError("packed cover matrix buffer length mismatch");
  }
  return { caseCount, entryCount, offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities };
}

export function kernelizeCoverPacked(solver, matrix, solutionCount) {
  if (!hasCoverExport(solver, solver.e.solver_cover_kernelize)) return null;
  const checked = assertPackedMatrix(matrix);
  return withCoverBuffers(solver, { offsets: checked.offsets, ids: checked.ids }, ({ offsets, ids }) => {
    const status = wasmU32(solver.e.solver_cover_kernelize(
      solver.ptr, offsets, checked.caseCount, ids, checked.entryCount, Number(solutionCount),
    ));
    if (status === U32_MAX) throw new Error("Rust cover kernelization failed");
    const caseCount = wasmU32(solver.e.solver_cover_kernel_case_count(solver.ptr));
    const kernelEntryCount = wasmU32(solver.e.solver_cover_kernel_entry_count(solver.ptr));
    const kernelSolutionCount = wasmU32(solver.e.solver_cover_kernel_solution_count(solver.ptr));
    const forcedCount = wasmU32(solver.e.solver_cover_kernel_forced_count(solver.ptr));
    const memory = solver.e.memory.buffer;
    const offsetsPtr = wasmU32(solver.e.solver_cover_kernel_offsets_ptr(solver.ptr));
    const idsPtr = wasmU32(solver.e.solver_cover_kernel_ids_ptr(solver.ptr));
    const solutionIdsPtr = wasmU32(solver.e.solver_cover_kernel_solution_ids_ptr(solver.ptr));
    const forcedPtr = wasmU32(solver.e.solver_cover_kernel_forced_ptr(solver.ptr));
    const kernelOffsets = caseCount
      ? new Uint32Array(memory, offsetsPtr, caseCount + 1).slice()
      : new Uint32Array([0]);
    const kernelIds = kernelEntryCount
      ? new Uint32Array(memory, idsPtr, kernelEntryCount).slice()
      : new Uint32Array(0);
    const solutionIds = kernelSolutionCount
      ? [...new Uint32Array(memory, solutionIdsPtr, kernelSolutionCount)]
      : [];
    const forced = forcedCount
      ? [...new Uint32Array(memory, forcedPtr, forcedCount)]
      : [];
    const cases = new Array(caseCount);
    for (let caseIndex = 0; caseIndex < caseCount; caseIndex += 1) {
      cases[caseIndex] = [...kernelIds.subarray(kernelOffsets[caseIndex], kernelOffsets[caseIndex + 1])];
    }
    return { cases, solutionIds, forced, entryCount: kernelEntryCount, backend: "rust-kernel" };
  });
}

export function solveCoverIdsPacked(solver, matrix, solutionCount) {
  if (!hasCoverExport(solver, solver.e.solver_cover_optimal)) return null;
  const checked = assertPackedMatrix(matrix, { requireQualities: true });
  if (!checked.caseCount) return { count: 0, selectedIds: [], qualityVector: [], searchedStates: 0 };
  return withCoverBuffers(
    solver,
    { offsets: checked.offsets, ids: checked.ids, qualities: checked.qualities },
    ({ offsets, ids, qualities }) => {
      const count = wasmU32(solver.e.solver_cover_optimal(
        solver.ptr, offsets, checked.caseCount, ids, qualities, checked.entryCount, solutionCount,
      ));
      if (count === U32_MAX) {
        return { count: Infinity, selectedIds: [], qualityVector: [], searchedStates: searchedStates(solver) };
      }
      return {
        count,
        selectedIds: readSelectedIds(solver, count, solutionCount, "invalid WASM numeric minimum-cover result"),
        qualityVector: readQualityVector(solver),
        searchedStates: searchedStates(solver),
      };
    },
  );
}

export const coverMethods = {
  kernelizeCover(rawCases, solutionCount) {
    if (!hasCoverExport(this, this.e.solver_cover_kernelize)) return null;
    return kernelizeCoverPacked(this, packNumericIdRows(rawCases), solutionCount);
  },

  solveCoverSizeIds(rawCases, solutionCount) {
    if (!hasCoverExport(this, this.e.solver_cover_size)) return null;
    if (!rawCases.length) return { count: 0, selectedIds: [], searchedStates: 0 };
    const matrix = packNumericIdRows(rawCases);
    return withCoverBuffers(this, { offsets: matrix.offsets, ids: matrix.ids }, ({ offsets, ids }) => {
      const count = wasmU32(this.e.solver_cover_size(
        this.ptr, offsets, matrix.caseCount, ids, matrix.entryCount, Number(solutionCount),
      ));
      if (count === U32_MAX) return { count: Infinity, selectedIds: [], searchedStates: searchedStates(this) };
      return {
        count,
        selectedIds: readSelectedIds(this, count, solutionCount, "invalid WASM numeric size-only result"),
        searchedStates: searchedStates(this),
      };
    });
  },

  solveCoverSize(coverage) {
    if (!hasCoverExport(this, this.e.solver_cover_size)) return null;
    const { rawCases, keys, keyIndex } = coverageUniverse(coverage);
    if (!rawCases.length) return { count: 0, keys: [], qualityVector: [], searchedStates: 0 };
    const matrix = packCoverageRows(rawCases, keyIndex);
    return withCoverBuffers(this, { offsets: matrix.offsets, ids: matrix.ids }, ({ offsets, ids }) => {
      const count = wasmU32(this.e.solver_cover_size(
        this.ptr, offsets, matrix.caseCount, ids, matrix.entryCount, keys.length,
      ));
      if (count === U32_MAX) return { count: Infinity, keys: [], qualityVector: [], searchedStates: searchedStates(this) };
      return {
        count,
        keys: readSelectedKeys(this, count, keys, "invalid WASM size-only minimum-cover result"),
        qualityVector: [],
        searchedStates: searchedStates(this),
      };
    });
  },

  solveCoverIds(rawCases, solutionCount) {
    if (!hasCoverExport(this, this.e.solver_cover_optimal)) return null;
    return solveCoverIdsPacked(this, packNumericQualityRows(rawCases, solutionCount), solutionCount);
  },

  solveCover(coverage, { qualityFor = null } = {}) {
    assertQualityProvider(qualityFor);
    if (qualityFor === null) return this.solveCoverSize(coverage);
    if (!hasCoverExport(this, this.e.solver_cover_optimal)) return null;
    const { rawCases, keys, keyIndex } = coverageUniverse(coverage);
    if (!rawCases.length) return { count: 0, keys: [], qualityVector: [], searchedStates: 0 };
    const matrix = packCoverageRows(rawCases, keyIndex, qualityFor);
    return withCoverBuffers(
      this,
      { offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities },
      ({ offsets, ids, qualities }) => {
        const count = wasmU32(this.e.solver_cover_optimal(
          this.ptr, offsets, matrix.caseCount, ids, qualities, matrix.entryCount, keys.length,
        ));
        if (count === U32_MAX) {
          return { count: Infinity, keys: [], qualityVector: [], searchedStates: searchedStates(this) };
        }
        return {
          count,
          keys: readSelectedKeys(this, count, keys, "invalid WASM minimum-cover result"),
          qualityVector: readQualityVector(this),
          searchedStates: searchedStates(this),
        };
      },
    );
  },

  // Synchronous, request-local reuse across bounded engines. Coverage and the
  // quality provider must remain immutable until close(); no global cache or
  // search state is retained. Allocation is lazy (DIRECT/unsupported/empty use
  // no matrix buffers). Close before refine and before closing the solver.
  createQualityCoverSession(coverage, { qualityFor = null, prepared = null } = {}) {
    assertQualityProvider(qualityFor);
    const owner = this;
    let closed = false;
    let universe;
    let packed;
    let buffers;
    const checkOpen = () => {
      if (closed) throw new Error('fixed-count session is closed');
    };
    const input = {
      universe() {
        checkOpen();
        return universe ??= prepared ? {
          rawCases: prepared.rawCases ?? prepared.cases, keys: prepared.keys,
          keyIndex: prepared.keyIndex ?? new Map(prepared.keys.map((key, id) => [key, id])),
        } : coverageUniverse(coverage);
      },
      packed() {
        checkOpen();
        if (!packed) {
          const { rawCases, keyIndex } = input.universe();
          // Numeric product inputs already own a packed matrix; Map inputs can
          // reuse the validated quality snapshot prepared before the cover-size stage.
          const matrix = prepared
            ? (numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null) ?? packNumericQualityRows(prepared.cases, prepared.keys.length))
            : packCoverageRows(rawCases, keyIndex, qualityFor);
          buffers = allocateWasmU32Buffers(owner, {
            offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities,
          });
          // Only counts and WASM pointers need to survive the first upload.
          packed = { matrix: { caseCount: matrix.caseCount, entryCount: matrix.entryCount },
            pointers: buffers.pointers };
        }
        return packed;
      },
    };
    return {
      solveQualityAtSize(provenMinimumCount, options = {}) {
        checkOpen();
        if (options.qualityFor !== undefined && options.qualityFor !== qualityFor) {
          throw new Error('fixed-count session quality provider cannot change');
        }
        return owner.solveQualityAtSize(coverage, provenMinimumCount, {
          ...options, qualityFor, [fixedCountInput]: input,
        });
      },
      close() {
        if (closed) return;
        closed = true;
        buffers?.close();
        buffers = packed = universe = prepared = null;
      },
    };
  },

  solveQualityAtSize(coverage, provenMinimumCount, options) {
    return runQualityAtSize(this, coverage, provenMinimumCount, options);
  },

  refineCoverQuality(prepared, initialSelected, { maxPasses = 16 } = {}) {
    if (!hasCoverExport(this, this.e.solver_cover_refine_2x2)) return null;
    const solutionCount = prepared.keys.length;
    const cached = numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null);
    const matrix = cached?.qualities
      ? cached
      : packNumericQualityRows(prepared.cases, solutionCount, { filterEmpty: false });
    const seedIds = Uint32Array.from(initialSelected);
    return withCoverBuffers(
      this,
      { offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities, seedIds },
      ({ offsets, ids, qualities, seedIds: seedPointer }) => {
        const passes = wasmU32(this.e.solver_cover_refine_2x2(
          this.ptr,
          offsets,
          matrix.caseCount,
          ids,
          qualities,
          matrix.entryCount,
          solutionCount,
          seedPointer,
          seedIds.length,
          Math.max(0, Math.floor(Number(maxPasses) || 0)),
        ));
        if (passes === U32_MAX) return null;
        return {
          selected: readSelectedIds(this, seedIds.length, solutionCount, null),
          qualityVector: readQualityVector(this),
          passes,
        };
      },
    );
  },
};

// Quality search assumes the size solver already proved this minimum on the same coverage.
// A feasible seed of an arbitrary larger size does not satisfy that precondition.
// lockedPrefix must contain threshold counts already proven optimal for this coverage and K, not just attained by the seed.
// `research` adds research-only flags; its `read(solver)` runs before the result vectors are released.
export function runQualityAtSize(solver, coverage, provenMinimumCount, {
  qualityFor = null,
  seedKeys = [],
  lockedPrefix = [],
  stateBudget = null,
  integrated = false,
  dominance = false,
  anyTie = false,
  [fixedCountInput]: input = null,
} = {}, research = null) {
  assertQualityProvider(qualityFor);
  if (qualityFor === null) throw new Error("solveQualityAtSize requires a positive quality provider");
  const plan = planAtCount(solver, { lockedPrefix, stateBudget, integrated, dominance, anyTie }, research);
  if (!plan) return null;

  const { rawCases, keys, keyIndex } = input ? input.universe() : coverageUniverse(coverage);
  if (!rawCases.length) return keyedQualityResult(emptyAtCount(provenMinimumCount), keys);
  const seedIds = Uint32Array.from(seedKeys.map((key) => {
    const id = keyIndex.get(key);
    if (id === undefined) throw new Error(`fixed-count seed key is not a candidate: ${key}`);
    return id;
  }));
  const shared = input?.packed();
  const matrix = shared?.matrix ?? packCoverageRows(rawCases, keyIndex, qualityFor);
  return keyedQualityResult(solveAtCount(solver, plan, matrix, shared?.pointers ?? null,
    keys.length, provenMinimumCount, seedIds, lockedPrefix), keys);
}

// Worker entry for a CSR matrix already indexed by candidate ID. Seeds are IDs
// in 0..solutionCount-1, so no key universe or numeric registration is built.
export function solveQualityAtSizePacked(solver, matrix, solutionCount, provenMinimumCount, {
  seedIds = [],
  lockedPrefix = [],
  stateBudget = null,
  integrated = false,
  dominance = false,
  anyTie = false,
} = {}) {
  const plan = planAtCount(solver, { lockedPrefix, stateBudget, integrated, dominance, anyTie }, null);
  if (!plan) return null;
  const checked = assertPackedMatrix(matrix, { requireQualities: true });
  if (!checked.caseCount) return emptyAtCount(provenMinimumCount);
  for (const id of seedIds) {
    if (!Number.isInteger(id) || id < 0 || id >= solutionCount) {
      throw new RangeError(`fixed-count seed id is not a candidate: ${id}`);
    }
  }
  const seeds = seedIds instanceof Uint32Array ? seedIds : Uint32Array.from(seedIds);
  return solveAtCount(solver, plan, checked, null, solutionCount, provenMinimumCount, seeds, lockedPrefix);
}

// Key-facing result shape shared by the coverage API and the quality workers.
export function keyedQualityResult(result, keys) {
  const { selectedIds, ...rest } = result;
  return { count: rest.count, keys: selectedIds.map((id) => keys[id]), ...rest };
}

function planAtCount(solver, { lockedPrefix, stateBudget, integrated, dominance, anyTie }, research) {
  const bounded = stateBudget != null;
  if (integrated && lockedPrefix.length) throw new Error("integrated fixed-K search does not accept lockedPrefix");
  if (bounded && lockedPrefix.length) throw new Error("bounded fixed-K probe does not accept lockedPrefix");
  if (dominance && !integrated) throw new Error("candidate dominance requires integrated fixed-K search");
  if (anyTie && lockedPrefix.length) throw new Error("lockedPrefix is incompatible with anyTie");
  if (!hasCoverExport(solver, solver.e.solver_cover_quality_at_size)) return null;
  const flags = (research?.flags ?? 0)
    | (integrated ? COVER_FLAGS.INTEGRATED : 0)
    | (dominance ? COVER_FLAGS.DOMINANCE : 0)
    | (!integrated && anyTie ? COVER_FLAGS.ANY_TIE : 0);
  // A state budget of 0 means unbounded.
  const budget = bounded ? Math.max(1, Math.min(0xfffffffd, Math.floor(Number(stateBudget) || 0))) : 0;
  return { flags, budget, read: research?.read ?? null };
}

function emptyAtCount(provenMinimumCount) {
  return Number(provenMinimumCount) === 0
    ? { count: 0, selectedIds: [], qualityVector: [], searchedStates: 0, completed: true }
    : { count: Infinity, selectedIds: [], qualityVector: [], searchedStates: 0, completed: false, error: true };
}

// `sharedPointers` are matrix buffers already resident in WASM (fixed-count sessions).
function solveAtCount(solver, { flags, budget, read }, matrix, sharedPointers,
  solutionCount, provenMinimumCount, seedIds, lockedPrefix) {
  const locked = Uint32Array.from(
    lockedPrefix.map((value) => Math.max(0, Math.floor(Number(value) || 0))),
  );
  return withCoverBuffers(
    solver,
    {
      ...(!sharedPointers ? { offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities } : {}),
      seedIds,
      locked,
    },
    ({ seedIds: seedPointer, locked: lockedPointer, ...matrixPointers }) => {
      const { offsets, ids, qualities } = sharedPointers ?? matrixPointers;
      const status = wasmU32(solver.e.solver_cover_quality_at_size(
        solver.ptr,
        offsets,
        matrix.caseCount,
        ids,
        qualities,
        matrix.entryCount,
        solutionCount,
        Number(provenMinimumCount),
        seedPointer,
        seedIds.length,
        lockedPointer,
        locked.length,
        budget,
        flags,
      ));
      if (status === U32_MAX) {
        return {
          count: Infinity,
          selectedIds: [],
          qualityVector: [],
          searchedStates: searchedStates(solver),
          completed: false,
          error: true,
        };
      }
      const completed = status !== 0xfffffffe;
      const selectedCount = completed ? status : Number(provenMinimumCount);
      const result = {
        count: selectedCount,
        selectedIds: readSelectedIds(solver, selectedCount, solutionCount, "invalid WASM fixed-count minimum-cover result"),
        qualityVector: readQualityVector(solver),
        searchedStates: searchedStates(solver),
        completed,
      };
      return read ? Object.assign(result, read(solver)) : result;
    },
  );
}
