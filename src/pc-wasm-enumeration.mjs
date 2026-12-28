import {
  requirePositiveQuality, DEFAULT_SOLUTION_WORD_STRIDE, U32_MAX, packQueuesIntoU32, queueBits,
  PatternSearchLimitError, U32_LIMIT_EXCEEDED, solutionKey, wasmU32,
} from "./pc-wasm-abi.mjs";

export const enumerationMethods = {
  saveOutcomesPattern(board, queues, useHold = true) {
    if (queues.length === 0) return new Uint32Array();
    return this._withPackedQueues(queues, (queuePointer, lengthPointer) => {
      try {
        const length = wasmU32(this.e.solver_save_outcomes_pattern(
          this.ptr, board, queuePointer, lengthPointer, queues.length, useHold ? 1 : 0,
        ));
        if (length === U32_LIMIT_EXCEEDED) throw new PatternSearchLimitError(this.patternDagLimits);
        if (length === U32_MAX) throw new Error("WASM saveOutcomesPattern failed");
        const pointer = wasmU32(this.e.solver_save_outcomes_ptr(this.ptr));
        return new Uint32Array(this.e.memory.buffer, pointer, length).slice();
      } finally {
        this.e.solver_release_scratch(this.ptr);
      }
    });
  },

  _withPackedQueues(queues, callback) {
    const count = queues.length;
    if (count === 0) return callback(0, 0);
    const queuePointer = wasmU32(this.e.wasm_alloc_u64(count));
    try {
      const lengthPointer = wasmU32(this.e.wasm_alloc(count));
      try {
        const queueBuffer = new Uint32Array(this.e.memory.buffer, queuePointer, count * 2);
        const lengthBuffer = new Uint8Array(this.e.memory.buffer, lengthPointer, count);
        packQueuesIntoU32(queues, queueBuffer, lengthBuffer);
        return callback(queuePointer, lengthPointer);
      } finally {
        this.e.wasm_dealloc(lengthPointer, count);
      }
    } finally {
      this.e.wasm_dealloc_u64(queuePointer, count);
    }
  },

  _readSolutionWords(count, includeQuality) {
    if (count <= 0) return [];
    const stride = wasmU32(this.e.solver_solution_word_stride());
    if (stride < DEFAULT_SOLUTION_WORD_STRIDE) throw new Error(`invalid solution word stride ${stride}`);
    const words = count * stride;
    const pointer = wasmU32(this.e.wasm_alloc_u64(words));
    try {
      const copied = wasmU32(this.e.solver_copy_solution_words(this.ptr, pointer, words));
      if (copied !== words) throw new Error(`WASM solution bulk copy failed: ${copied}/${words}`);
      const buffer = new BigUint64Array(this.e.memory.buffer, pointer, words);
      const fields = includeQuality && new Uint32Array(this.e.memory.buffer, pointer, words * 2);
      const output = new Array(count);
      for (let index = 0; index < count; index += 1) {
        const base = index * stride;
        const masks = [
          buffer[base],
          buffer[base + 1],
          buffer[base + 2],
          buffer[base + 3],
          buffer[base + 4],
          buffer[base + 5],
          buffer[base + 6],
        ];
        const key = solutionKey(masks);
        output[index] = includeQuality ? {
          masks,
          key,
          orderCount: requirePositiveQuality(fields[base * 2 + 14], {
            key,
            label: "orderCount",
          }),
          quality: requirePositiveQuality(fields[base * 2 + 15], { key }),
          saved: fields[base * 2 + 16],
        } : { masks, key };
      }
      return output;
    } finally {
      this.e.wasm_dealloc_u64(pointer, words);
    }
  },

  canPc(board, queue, useHold = true) {
    return Boolean(this.e.solver_can_pc(
      this.ptr,
      board,
      queueBits(queue),
      queue.length,
      useHold ? 1 : 0,
    ));
  },

  firstBoards(board, piece) {
    const capacity = 4 * 60; // Four orientations per cell at the maximum height.
    const pointer = wasmU32(this.e.wasm_alloc_u64(capacity));
    try {
      const count = this.e.solver_first_boards(this.ptr, board, piece, pointer);
      return new BigUint64Array(this.e.memory.buffer, pointer, count).slice();
    } finally {
      this.e.wasm_dealloc_u64(pointer, capacity);
    }
  },

  nodeCount() {
    return Number(this.e.solver_nodes(this.ptr));
  },

  probeCanPc(board, queue, useHold = true, nodeBudget = 1024) {
    const before = this.nodeCount();
    const status = this.e.solver_probe_can_pc(this.ptr, board, queueBits(queue), queue.length,
      useHold ? 1 : 0, Math.max(0, Math.min(0xffffffff, Math.floor(nodeBudget))));
    return { completed: status < 2, value: status === 1, nodes: this.nodeCount() - before };
  },

  canPcManyScalar(board, queues, useHold = true) {
    return this._runCanPcMany("solver_can_pc_many", false, board, queues, useHold);
  },

  canPcPatternMany(board, queues, useHold = true) {
    return this._runCanPcMany("solver_can_pc_pattern_many", true, board, queues, useHold);
  },

  _runCanPcMany(exportName, checkLimit, board, queues, useHold) {
    if (queues.length === 0) return [];
    return this._withPackedQueues(queues, (queuePointer, lengthPointer) => {
      const outputPointer = wasmU32(this.e.wasm_alloc(queues.length));
      try {
        const status = this.e[exportName](
          this.ptr,
          board,
          queuePointer,
          lengthPointer,
          queues.length,
          useHold ? 1 : 0,
          outputPointer,
        );
        if (checkLimit && status === 2) throw new PatternSearchLimitError(this.patternDagLimits);
        if (status !== 1) throw new Error(checkLimit ? "WASM canPcPatternMany failed" : "WASM canPcMany failed");
        return Array.from(
          new Uint8Array(this.e.memory.buffer, outputPointer, queues.length),
          (value) => value !== 0,
        );
      } finally {
        this.e.wasm_dealloc(outputPointer, queues.length);
      }
    });
  },

  enumeratePc(board, queue, useHold = true) {
    const count = wasmU32(this.e.solver_enumerate_pc(
      this.ptr,
      board,
      queueBits(queue),
      queue.length,
      useHold ? 1 : 0,
    ));
    return this._readSolutionWords(count, true);
  },

  bestPc(board, queue, useHold = true) {
    const count = wasmU32(this.e.solver_best_pc(
      this.ptr,
      board,
      queueBits(queue),
      queue.length,
      useHold ? 1 : 0,
    ));
    return this._readSolutionWords(count, true)[0] ?? null;
  },

  enumeratePcGeometry(board, queue, useHold = true) {
    const count = wasmU32(this.e.solver_enumerate_pc_geometry(this.ptr, board, queueBits(queue), queue.length, useHold ? 1 : 0));
    return this._readSolutionWords(count, false);
  },

  enumeratePcPatternCompact(board, queues, useHold = true) {
    if (!queues.length) return null;
    return this._withPackedQueues(queues, (queuePointer, lengthPointer) => {
      try {
        const count = wasmU32(this.e.solver_enumerate_pc_pattern(this.ptr, board, queuePointer, lengthPointer, queues.length, useHold ? 1 : 0));
        if (count === U32_LIMIT_EXCEEDED) throw new PatternSearchLimitError(this.patternDagLimits);
        if (count === U32_MAX) throw new Error('WASM compact pattern enumeration failed');
        const offsetsPtr = wasmU32(this.e.solver_pattern_offsets_ptr(this.ptr));
        const offsets = new Uint32Array(this.e.memory.buffer, offsetsPtr, count + 1).slice();
        const entries = offsets[count];
        const casesPtr = wasmU32(this.e.solver_pattern_cases_ptr(this.ptr));
        const caseIds = new Uint32Array(this.e.memory.buffer, casesPtr, entries).slice();
        const qualitiesPtr = wasmU32(this.e.solver_pattern_qualities_ptr(this.ptr));
        const qualities = new Uint32Array(this.e.memory.buffer, qualitiesPtr, entries).slice();
        const stride = wasmU32(this.e.solver_solution_word_stride());
        const words = count * stride, pointer = wasmU32(this.e.wasm_alloc_u64(words));
        try {
          if (wasmU32(this.e.solver_copy_solution_words(this.ptr, pointer, words)) !== words) throw new Error('compact solution copy failed');
          // Native WASM memory is little-endian. Keep geometry as two u32 words
          // per mask until a selected solution actually needs Fumen materialization.
          const geometry = new Uint32Array(this.e.memory.buffer, pointer, words * 2).slice();
          return { count, stride: stride * 2, geometry, offsets, caseIds, qualities };
        } finally { this.e.wasm_dealloc_u64(pointer, words); }
      } finally {
        this.e.solver_release_scratch(this.ptr);
      }
    });
  },

  enumeratePcPath(board, queues, useHold = true) {
    if (!queues.length) return { solutions: [], coverageCounts: new Uint32Array(0) };
    return this._withPackedQueues(queues, (queuePointer, lengthPointer) => {
      try {
        const count = wasmU32(this.e.solver_enumerate_pc_path(this.ptr, board, queuePointer, lengthPointer, queues.length, useHold ? 1 : 0));
        if (count === U32_LIMIT_EXCEEDED) throw new PatternSearchLimitError(this.patternDagLimits);
        if (count === U32_MAX) throw new Error('WASM path geometry enumeration failed');
        const solutions = this._readSolutionWords(count, false);
        const countsPtr = wasmU32(this.e.solver_path_coverage_counts_ptr(this.ptr));
        const coverageCounts = new Uint32Array(this.e.memory.buffer, countsPtr, count).slice();
        return { solutions, coverageCounts };
      } finally {
        this.e.solver_release_scratch(this.ptr);
      }
    });
  },

  perSaveBest(board, queue, useHold = true) {
    const count = wasmU32(this.e.solver_per_save_best(
      this.ptr,
      board,
      queueBits(queue),
      queue.length,
      useHold ? 1 : 0,
    ));
    return this._readSolutionWords(count, true);
  }
};
