import {
  coverageUniverse,
  packCoverageRows,
  packNumericIdRows,
  packNumericQualityRows,
  withWasmU32Buffers,
  allocateWasmU32Buffers,
} from "./pc-wasm-cover-matrix.mjs";
import { assertQualityProvider, requirePositiveQuality } from "./quality-contract.mjs";
import { U32_MAX, wasmU32 } from "./pc-wasm-abi.mjs";
import { numericPacked } from "./numeric-cover-data.mjs";

const fixedCountInput = Symbol('fixed-count-input');

function searchedStates(solver) {
  return Number(solver.e.solver_min_cover_searched_states?.(solver.ptr) ?? 0n);
}

function readQualityVector(solver) {
  const count = wasmU32(solver.e.solver_min_cover_quality_len(solver.ptr));
  const qualityVector = [];
  for (let index = 0; index < count; index += 1) {
    qualityVector.push(wasmU32(solver.e.solver_min_cover_quality(solver.ptr, index)));
  }
  return qualityVector;
}

function readSelectedKeys(solver, count, keys, errorMessage) {
  const selected = [];
  for (let index = 0; index < count; index += 1) {
    const id = wasmU32(solver.e.solver_min_cover_selected(solver.ptr, index));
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

export function primaryKernelizePacked(solver, matrix, solutionCount) {
  if (!solver.e.solver_primary_kernelize || !solver.e.wasm_alloc_u32 || !solver.e.wasm_dealloc_u32) return null;
  const checked = assertPackedMatrix(matrix);
  return withWasmU32Buffers(solver, { offsets: checked.offsets, ids: checked.ids }, ({ offsets, ids }) => {
    const status = wasmU32(solver.e.solver_primary_kernelize(
      solver.ptr, offsets, checked.caseCount, ids, checked.entryCount, Number(solutionCount),
    ));
    if (status === U32_MAX) throw new Error("Rust primary kernelization failed");
    const caseCount = wasmU32(solver.e.solver_primary_kernel_case_count(solver.ptr));
    const kernelEntryCount = wasmU32(solver.e.solver_primary_kernel_entry_count(solver.ptr));
    const kernelSolutionCount = wasmU32(solver.e.solver_primary_kernel_solution_count(solver.ptr));
    const forcedCount = wasmU32(solver.e.solver_primary_kernel_forced_count(solver.ptr));
    const memory = solver.e.memory.buffer;
    const offsetsPtr = wasmU32(solver.e.solver_primary_kernel_offsets_ptr(solver.ptr));
    const idsPtr = wasmU32(solver.e.solver_primary_kernel_ids_ptr(solver.ptr));
    const solutionIdsPtr = wasmU32(solver.e.solver_primary_kernel_solution_ids_ptr(solver.ptr));
    const forcedPtr = wasmU32(solver.e.solver_primary_kernel_forced_ptr(solver.ptr));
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

export function minimumCoverIdsPacked(solver, matrix, solutionCount) {
  if (!solver.e.solver_min_cover || !solver.e.wasm_alloc_u32 || !solver.e.wasm_dealloc_u32) return null;
  const checked = assertPackedMatrix(matrix, { requireQualities: true });
  if (!checked.caseCount) return { count: 0, selectedIds: [], qualityVector: [], searchedStates: 0 };
  return withWasmU32Buffers(
    solver,
    { offsets: checked.offsets, ids: checked.ids, qualities: checked.qualities },
    ({ offsets, ids, qualities }) => {
      const count = wasmU32(solver.e.solver_min_cover(
        solver.ptr, offsets, checked.caseCount, ids, qualities, checked.entryCount, solutionCount,
      ));
      if (count === U32_MAX) {
        return { count: Infinity, selectedIds: [], qualityVector: [], searchedStates: searchedStates(solver) };
      }
      const selectedIds = [];
      for (let index = 0; index < count; index += 1) {
        const id = wasmU32(solver.e.solver_min_cover_selected(solver.ptr, index));
        if (id >= solutionCount) throw new Error("invalid WASM numeric minimum-cover result");
        selectedIds.push(id);
      }
      return {
        count,
        selectedIds,
        qualityVector: readQualityVector(solver),
        searchedStates: searchedStates(solver),
      };
    },
  );
}

export const minCoverMethods = {
  primaryKernelize(rawCases, solutionCount) {
    if (!this.e.solver_primary_kernelize || !this.e.wasm_alloc_u32 || !this.e.wasm_dealloc_u32) return null;
    return primaryKernelizePacked(this, packNumericIdRows(rawCases), solutionCount);
  },

  minimumCoverCardinalityIds(rawCases, solutionCount) {
    if (!this.e.solver_min_cover_cardinality || !this.e.wasm_alloc_u32 || !this.e.wasm_dealloc_u32) return null;
    if (!rawCases.length) return { count: 0, selectedIds: [], searchedStates: 0 };
    const matrix = packNumericIdRows(rawCases);
    return withWasmU32Buffers(this, { offsets: matrix.offsets, ids: matrix.ids }, ({ offsets, ids }) => {
      const count = wasmU32(this.e.solver_min_cover_cardinality(
        this.ptr, offsets, matrix.caseCount, ids, matrix.entryCount, Number(solutionCount),
      ));
      if (count === U32_MAX) return { count: Infinity, selectedIds: [], searchedStates: searchedStates(this) };
      const selectedIds = [];
      for (let index = 0; index < count; index += 1) {
        const id = wasmU32(this.e.solver_min_cover_selected(this.ptr, index));
        if (id >= solutionCount) throw new Error("invalid WASM numeric cardinality-only result");
        selectedIds.push(id);
      }
      return { count, selectedIds, searchedStates: searchedStates(this) };
    });
  },

  minimumCoverCardinality(coverage) {
    if (!this.e.solver_min_cover_cardinality || !this.e.wasm_alloc_u32 || !this.e.wasm_dealloc_u32) return null;
    const { rawCases, keys, keyIndex } = coverageUniverse(coverage);
    if (!rawCases.length) return { count: 0, keys: [], qualityVector: [], searchedStates: 0 };
    const matrix = packCoverageRows(rawCases, keyIndex);
    return withWasmU32Buffers(this, { offsets: matrix.offsets, ids: matrix.ids }, ({ offsets, ids }) => {
      const count = wasmU32(this.e.solver_min_cover_cardinality(
        this.ptr, offsets, matrix.caseCount, ids, matrix.entryCount, keys.length,
      ));
      if (count === U32_MAX) return { count: Infinity, keys: [], qualityVector: [], searchedStates: searchedStates(this) };
      return {
        count,
        keys: readSelectedKeys(this, count, keys, "invalid WASM cardinality-only minimum-cover result"),
        qualityVector: [],
        searchedStates: searchedStates(this),
      };
    });
  },

  minimumCoverIds(rawCases, solutionCount) {
    if (!this.e.solver_min_cover || !this.e.wasm_alloc_u32 || !this.e.wasm_dealloc_u32) return null;
    return minimumCoverIdsPacked(this, packNumericQualityRows(rawCases, solutionCount), solutionCount);
  },

  minimumCover(coverage, { qualityFor = null } = {}) {
    assertQualityProvider(qualityFor);
    if (qualityFor === null) return this.minimumCoverCardinality(coverage);
    if (!this.e.solver_min_cover || !this.e.wasm_alloc_u32 || !this.e.wasm_dealloc_u32) return null;
    const { rawCases, keys, keyIndex } = coverageUniverse(coverage);
    if (!rawCases.length) return { count: 0, keys: [], qualityVector: [], searchedStates: 0 };
    const matrix = packCoverageRows(rawCases, keyIndex, qualityFor);
    return withWasmU32Buffers(
      this,
      { offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities },
      ({ offsets, ids, qualities }) => {
        const count = wasmU32(this.e.solver_min_cover(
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
  createMinimumCoverAtCountSession(coverage, { qualityFor = null, prepared = null } = {}) {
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
          // reuse the validated quality snapshot prepared before primary.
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
      minimumCoverAtCount(exactCount, options = {}) {
        checkOpen();
        if (options.qualityFor !== undefined && options.qualityFor !== qualityFor) {
          throw new Error('fixed-count session quality provider cannot change');
        }
        return owner.minimumCoverAtCount(coverage, exactCount, {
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

  minimumCoverAtCount(coverage, exactCount, {
    qualityFor = null,
    seedKeys = [],
    lockedPrefix = [],
    stateBudget = null,
    integrated = false,
    dominance = false,
    partitioned = false,
    proofProgress = false,
    [fixedCountInput]: input = null,
  } = {}) {
    assertQualityProvider(qualityFor);
    if (qualityFor === null) throw new Error("minimumCoverAtCount requires a positive human-quality provider");
    const bounded = stateBudget != null;
    if (typeof proofProgress !== 'boolean' || (proofProgress && (integrated || !bounded || lockedPrefix.length))) {
      throw new Error('proof progress requires a bounded threshold call without imported locks');
    }
    if (proofProgress && (!this.e.solver_min_cover_at_count_progress_bounded ||
        !this.e.solver_min_cover_proven_prefix_len || !this.e.solver_min_cover_proven_prefix)) {
      throw new Error('threshold proof progress export is unavailable in this WASM');
    }
    if (integrated && lockedPrefix.length) throw new Error("integrated fixed-K search does not accept lockedPrefix");
    if (bounded && lockedPrefix.length) throw new Error("bounded fixed-K probe does not accept lockedPrefix");
    if (dominance && !integrated) throw new Error("candidate dominance preview requires integrated fixed-K search");
    if (typeof partitioned !== 'boolean') throw new Error('partitioned must be a boolean');
    if (partitioned && (!integrated || dominance)) throw new Error('partitioned search requires integrated without dominance');
    if (partitioned && !this.e.solver_min_cover_at_count_integrated_partitioned_bounded) {
      throw new Error('partitioned integrated export is unavailable in this WASM');
    }
    const exactExport = this.e.solver_min_cover_at_count_locked;
    const boundedExport = integrated
      ? (partitioned ? this.e.solver_min_cover_at_count_integrated_partitioned_bounded : dominance
        ? this.e.solver_min_cover_at_count_integrated_dominance_bounded
        : this.e.solver_min_cover_at_count_integrated_bounded)
      : (proofProgress ? this.e.solver_min_cover_at_count_progress_bounded : this.e.solver_min_cover_at_count_bounded);
    if ((integrated || bounded ? !boundedExport : !exactExport) || !this.e.wasm_alloc_u32 || !this.e.wasm_dealloc_u32) return null;

    const { rawCases, keys, keyIndex } = input ? input.universe() : coverageUniverse(coverage);
    if (!rawCases.length) {
      const completed = Number(exactCount) === 0;
      return completed
        ? { count: 0, keys: [], qualityVector: [], searchedStates: 0, completed: true }
        : { count: Infinity, keys: [], qualityVector: [], searchedStates: 0, completed: false, error: true };
    }
    const seedIds = Uint32Array.from(seedKeys.map((key) => {
      const id = keyIndex.get(key);
      if (id === undefined) throw new Error(`fixed-count seed key is not a candidate: ${key}`);
      return id;
    }));
    const locked = Uint32Array.from(
      lockedPrefix.map((value) => Math.max(0, Math.floor(Number(value) || 0))),
    );
    const shared = input?.packed();
    const matrix = shared?.matrix ?? packCoverageRows(rawCases, keyIndex, qualityFor);

    return withWasmU32Buffers(
      this,
      {
        ...(!shared ? { offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities } : {}),
        seedIds,
        locked,
      },
      ({ seedIds: seedPointer, locked: lockedPointer, ...matrixPointers }) => {
        const { offsets, ids, qualities } = shared?.pointers ?? matrixPointers;
        let status;
        if (integrated || bounded) {
          const budget = bounded
            ? Math.max(1, Math.min(0xfffffffd, Math.floor(Number(stateBudget) || 0)))
            : 0;
          status = wasmU32(boundedExport(
            this.ptr,
            offsets,
            matrix.caseCount,
            ids,
            qualities,
            matrix.entryCount,
            keys.length,
            Number(exactCount),
            seedPointer,
            seedIds.length,
            budget,
          ));
        } else {
          status = wasmU32(exactExport(
            this.ptr,
            offsets,
            matrix.caseCount,
            ids,
            qualities,
            matrix.entryCount,
            keys.length,
            Number(exactCount),
            seedPointer,
            seedIds.length,
            lockedPointer,
            locked.length,
          ));
        }
        const statusU32 = status >>> 0;
        if (statusU32 === U32_MAX) {
          return {
            count: Infinity,
            keys: [],
            qualityVector: [],
            searchedStates: searchedStates(this),
            completed: false,
            error: true,
          };
        }
        const completed = statusU32 !== 0xfffffffe;
        const selectedCount = completed ? statusU32 : Number(exactCount);
        const provenPrefix = proofProgress ? Array.from({
          length: wasmU32(this.e.solver_min_cover_proven_prefix_len(this.ptr)),
        }, (_, index) => wasmU32(this.e.solver_min_cover_proven_prefix(this.ptr, index))) : undefined;
        return {
          count: completed ? statusU32 : Number(exactCount),
          keys: readSelectedKeys(this, selectedCount, keys, "invalid WASM fixed-count minimum-cover result"),
          qualityVector: readQualityVector(this),
          searchedStates: searchedStates(this),
          completed,
          ...(proofProgress ? { provenPrefix } : {}),
        };
      },
    );
  },

  refineMinimumCoverQuality(prepared, initialSelected, { maxPasses = 16 } = {}) {
    if (!this.e.solver_refine_2x2 || !this.e.wasm_alloc_u32 || !this.e.wasm_dealloc_u32) return null;
    const solutionCount = prepared.keys.length;
    const cached = numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null);
    let matrix;
    if (cached && cached.qualities) {
      matrix = cached;
    } else {
      const cases = prepared.cases;
      let entryCount = 0;
      for (let r = 0; r < cases.length; r += 1) entryCount += cases[r].length;
      const offsets = new Uint32Array(cases.length + 1);
      const ids = new Uint32Array(entryCount);
      const qualities = new Uint32Array(entryCount);
      let pos = 0;
      for (let r = 0; r < cases.length; r += 1) {
        offsets[r] = pos;
        const row = cases[r];
        for (let i = 0; i < row.length; i += 1) {
          const id = Number(row[i][0]);
          if (!Number.isInteger(id) || id < 0 || id >= solutionCount) {
            throw new Error(`invalid numeric minimum-cover candidate ${row[i][0]}`);
          }
          ids[pos] = id;
          qualities[pos] = requirePositiveQuality(row[i][1], { key: id, caseId: r });
          pos += 1;
        }
      }
      offsets[cases.length] = pos;
      matrix = { caseCount: cases.length, entryCount, offsets, ids, qualities };
    }
    const seedIds = Uint32Array.from(initialSelected);
    return withWasmU32Buffers(
      this,
      { offsets: matrix.offsets, ids: matrix.ids, qualities: matrix.qualities, seedIds },
      ({ offsets, ids, qualities, seedIds: seedPointer }) => {
        const passes = wasmU32(this.e.solver_refine_2x2(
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
        const selected = new Array(seedIds.length);
        for (let i = 0; i < seedIds.length; i += 1) {
          selected[i] = wasmU32(this.e.solver_min_cover_selected(this.ptr, i));
        }
        return {
          selected,
          qualityVector: readQualityVector(this),
          passes,
        };
      },
    );
  },
};
