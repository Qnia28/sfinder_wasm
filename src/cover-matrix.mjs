import {
  assertQualityProvider, compareStableKeys, requirePositiveQuality, TETRIS_DISPLAY_ORDER, RUST_PIECE_ORDER, wasmU32,
} from './pc-wasm-abi.mjs';

export function checkCompactQuality(qualities, edgeIndex, u32Qualities, u32Len, key, caseId) {
  const q = qualities[edgeIndex];
  if (u32Qualities && edgeIndex < u32Len) {
    if (q === 0) requirePositiveQuality(q, { key, caseId });
  } else {
    requirePositiveQuality(q, { key, caseId });
  }
  return q;
}

export function canonicalKeyOrder(allKeys) {
  const order = new Array(allKeys.length);
  for (let i = 0; i < allKeys.length; i += 1) order[i] = i;
  order.sort((a, b) => compareStableKeys(allKeys[a], allKeys[b]));
  return order;
}

// Request-owned numeric matrix metadata. Weak keys cannot retain a completed request.
const matrices = new WeakMap();
const packedRows = new WeakMap();

export function registerNumericCoverage(coverage, prepared, packed) {
  matrices.set(coverage, prepared);
  packedRows.set(prepared, packed);
  packedRows.set(prepared.rawCases, packed);
  const desc = Object.getOwnPropertyDescriptor(prepared, 'sizeCases');
  if (desc && !desc.get && prepared.sizeCases) packedRows.set(prepared.sizeCases, packed);
}

export const numericPrepared = coverage => matrices.get(coverage);
export const numericPacked = rows => packedRows.get(rows);

// Production CSR callers (Rust enumeration and validated filter tasks) emit unique candidate IDs per row.
export function createNumericCoverageFromCsr({
  keys,
  orderedCaseIds,
  offsets,
  ids,
  qualities,
  coverageCounts,
  maxQuality = 0,
}) {
  const caseCount = orderedCaseIds.length;
  const entryCount = ids.length;
  const keyIndex = new Map();
  for (let i = 0; i < keys.length; i += 1) keyIndex.set(keys[i], i);
  const rawCases = new Array(caseCount);
  for (let i = 0; i < caseCount; i += 1) rawCases[i] = { caseId: orderedCaseIds[i] };

  const packed = { caseCount, entryCount, offsets, ids, qualities };
  let cachedCases = null;
  let cachedSizeCases = null;
  let caseIndex = null;

  const prepared = {
    keys,
    keyIndex,
    rawCases,
    entryCount,
    maxQuality,
    get cases() {
      if (!cachedCases) {
        cachedCases = new Array(caseCount);
        for (let ci = 0; ci < caseCount; ci += 1) {
          const start = offsets[ci], end = offsets[ci + 1], len = end - start;
          const row = new Array(len);
          for (let k = 0; k < len; k += 1) row[k] = [ids[start + k], qualities[start + k]];
          cachedCases[ci] = row;
        }
      }
      return cachedCases;
    },
    get sizeCases() {
      if (!cachedSizeCases) {
        cachedSizeCases = new Array(caseCount);
        for (let ci = 0; ci < caseCount; ci += 1) {
          const start = offsets[ci], end = offsets[ci + 1], len = end - start;
          const row = new Array(len);
          for (let k = 0; k < len; k += 1) row[k] = ids[start + k];
          cachedSizeCases[ci] = row;
        }
        packedRows.set(cachedSizeCases, packed);
      }
      return cachedSizeCases;
    },
  };

  function keySet(index) {
    const start = offsets[index], end = offsets[index + 1];
    return {
      size: end - start,
      has(key) {
        const target = keyIndex.get(key);
        if (target === undefined) return false;
        for (let e = start; e < end; e += 1) if (ids[e] === target) return true;
        return false;
      },
      *[Symbol.iterator]() {
        for (let e = start; e < end; e += 1) yield keys[ids[e]];
      },
    };
  }

  const coverage = {
    size: caseCount,
    *entries() {
      for (let i = 0; i < caseCount; i += 1) yield [orderedCaseIds[i], keySet(i)];
    },
    *values() {
      for (let i = 0; i < caseCount; i += 1) yield keySet(i);
    },
    [Symbol.iterator]() { return this.entries(); },
    toMap() {
      const map = new Map();
      for (let i = 0; i < caseCount; i += 1) {
        const set = new Set();
        for (let e = offsets[i], end = offsets[i + 1]; e < end; e += 1) set.add(keys[ids[e]]);
        map.set(orderedCaseIds[i], set);
      }
      return map;
    },
  };

  registerNumericCoverage(coverage, prepared, packed);

  const qualityIndex = {
    get(caseId) {
      if (!caseIndex) {
        caseIndex = new Map();
        for (let i = 0; i < caseCount; i += 1) caseIndex.set(orderedCaseIds[i], i);
      }
      const ci = caseIndex.get(caseId);
      if (ci === undefined) return undefined;
      const start = offsets[ci], end = offsets[ci + 1];
      return {
        get(key) {
          const target = keyIndex.get(key);
          if (target === undefined) return undefined;
          for (let e = start; e < end; e += 1) if (ids[e] === target) return qualities[e];
          return undefined;
        },
      };
    },
  };

  return { coverage, qualityIndex, prepared, coverageCount: key => coverageCounts[keyIndex.get(key)] ?? 0 };
}

function popcount32(n) {
  n -= (n >>> 1) & 0x55555555;
  n = (n & 0x33333333) + ((n >>> 2) & 0x33333333);
  return Math.imul((n + (n >>> 4)) & 0x0f0f0f0f, 0x01010101) >>> 24;
}

const pieceIndices = [...TETRIS_DISPLAY_ORDER].map(piece => RUST_PIECE_ORDER.indexOf(piece));

// The compact buffers belong to this request, independently of later WASM calls.
export function compactGeometry(compact) {
  const { count, geometry, stride } = compact;
  const keys = new Array(count);
  for (let si = 0; si < count; si += 1) {
    const base = si * stride;
    let key = '';
    for (let pi = 0; pi < 7; pi += 1) {
      const lo = geometry[base + pi * 2];
      const hi = geometry[base + pi * 2 + 1];
      const hex = hi ? hi.toString(16) + lo.toString(16).padStart(8, '0') : lo.toString(16);
      key = pi === 0 ? hex : `${key}:${hex}`;
    }
    keys[si] = key;
  }

  let index = null;
  const materialized = new Map();

  return {
    keys,
    usage(si) {
      const start = si * stride;
      const out = new Uint8Array(7);
      for (let di = 0; di < 7; di += 1) {
        const pi = pieceIndices[di];
        out[di] = (popcount32(geometry[start + pi * 2]) + popcount32(geometry[start + pi * 2 + 1])) >>> 2;
      }
      return out;
    },
    usagePacked(si) {
      const start = si * stride;
      let packed = 0;
      for (let di = 0; di < 7; di += 1) {
        const pi = pieceIndices[di];
        const count = (popcount32(geometry[start + pi * 2]) + popcount32(geometry[start + pi * 2 + 1])) >>> 2;
        packed |= count << (di * 4);
      }
      return packed;
    },
    byKey: {
      get(key) {
        if (materialized.has(key)) return materialized.get(key);
        if (!index) {
          index = new Map();
          for (let id = 0; id < count; id += 1) index.set(keys[id], id);
        }
        const si = index.get(key);
        if (si === undefined) return undefined;
        const start = si * stride;
        const masks = new Array(7);
        for (let pi = 0; pi < 7; pi += 1) {
          masks[pi] = BigInt(geometry[start + pi * 2]) | (BigInt(geometry[start + pi * 2 + 1]) << 32n);
        }
        const solution = { key, masks, orderCount: geometry[start + 14], saved: geometry[start + 16] };
        materialized.set(key, solution);
        return solution;
      },
    },
  };
}

// Solution-major compact edges -> one case-major CSR per group. Each group keeps the
// solutions with edges in `order`, its rows in `rowCases`, and edges in solution order.
// Without edgeGroup every edge belongs to group 0; edges of a group without layout are dropped.
export function transposeCompactCsr(compact, keys, cases, order, groups, { edgeGroup, keepBits } = {}) {
  const layouts = groups.map(group => group && compactGroupLayout(group, keys, cases, order, compact.count));
  for (let si = 0; si < compact.count; si += 1) {
    for (let ei = compact.offsets[si], end = compact.offsets[si + 1]; ei < end; ei += 1) {
      if (keepBits && !(keepBits[ei >>> 3] & (1 << (ei & 7)))) continue;
      const layout = layouts[edgeGroup ? edgeGroup[ei] : 0];
      if (!layout) continue;
      const wp = layout.writePos[layout.rowOfCase[compact.caseIds[ei]]]++;
      layout.csr.ids[wp] = layout.solMap[si];
      layout.csr.qualities[wp] = compact.qualities[ei];
    }
  }
  return layouts.map(layout => layout?.csr ?? null);
}

function compactGroupLayout({ solCounts, rowCases, caseLengths }, keys, cases, order, solTotal) {
  const solMap = new Int32Array(solTotal).fill(-1);
  const groupKeys = [];
  const counts = [];
  for (let rank = 0; rank < order.length; rank += 1) {
    const si = order[rank];
    const c = solCounts[si];
    if (c > 0) {
      solMap[si] = groupKeys.length;
      groupKeys.push(keys[si]);
      counts.push(c);
    }
  }
  const rowCount = rowCases.length;
  const orderedCaseIds = new Array(rowCount);
  const rowOfCase = new Int32Array(cases.length).fill(-1);
  const offsets = new Uint32Array(rowCount + 1);
  const writePos = new Uint32Array(rowCount);
  let pos = 0;
  for (let r = 0; r < rowCount; r += 1) {
    const ci = rowCases[r];
    rowOfCase[ci] = r;
    orderedCaseIds[r] = cases[ci].caseId;
    offsets[r] = pos;
    writePos[r] = pos;
    pos += caseLengths[ci];
  }
  offsets[rowCount] = pos;
  return {
    solMap,
    rowOfCase,
    writePos,
    csr: {
      keys: groupKeys,
      orderedCaseIds,
      offsets,
      ids: new Uint32Array(pos),
      qualities: new Uint32Array(pos),
      coverageCounts: Uint32Array.from(counts),
    },
  };
}

export function packNumericIdRows(rawCases, { filterEmpty = false } = {}) {
  if (!filterEmpty && numericPacked(rawCases)) return { ...numericPacked(rawCases), cases: rawCases };
  const cases = filterEmpty ? rawCases.filter((row) => row?.length) : rawCases;
  let entryCount = 0;
  for (const row of cases) entryCount += row.length;
  const offsets = new Uint32Array(cases.length + 1);
  const ids = new Uint32Array(entryCount);
  let position = 0;
  for (let caseIndex = 0; caseIndex < cases.length; caseIndex += 1) {
    offsets[caseIndex] = position;
    for (const id of cases[caseIndex]) ids[position++] = id;
  }
  offsets[cases.length] = position;
  return { cases, caseCount: cases.length, entryCount, offsets, ids };
}

export function packNumericQualityRows(rawCases, solutionCount, { filterEmpty = true } = {}) {
  const cases = filterEmpty ? rawCases.filter((row) => row?.length) : rawCases;
  let entryCount = 0;
  for (const row of cases) entryCount += row.length;
  const offsets = new Uint32Array(cases.length + 1);
  const ids = new Uint32Array(entryCount);
  const qualities = new Uint32Array(entryCount);
  let position = 0;
  for (let caseIndex = 0; caseIndex < cases.length; caseIndex += 1) {
    offsets[caseIndex] = position;
    for (const entry of cases[caseIndex]) {
      const id = Number(entry[0]);
      if (!Number.isInteger(id) || id < 0 || id >= solutionCount) {
        throw new Error(`invalid numeric minimum-cover candidate ${entry[0]}`);
      }
      ids[position] = id;
      qualities[position] = requirePositiveQuality(entry[1], { key: id, caseId: caseIndex });
      position += 1;
    }
  }
  offsets[cases.length] = position;
  return { cases, caseCount: cases.length, entryCount, offsets, ids, qualities };
}

export function coverageUniverse(coverage) {
  if (numericPrepared(coverage)) return numericPrepared(coverage);
  const rawCases = [];
  const keySet = new Set();
  for (const [caseId, solutions] of coverage) {
    if (!solutions?.size) continue;
    const row = [...solutions];
    for (const key of row) keySet.add(key);
    rawCases.push({ caseId, row });
  }
  const keys = [...keySet].sort();
  const keyIndex = new Map(keys.map((key, index) => [key, index]));
  return { rawCases, keys, keyIndex };
}

export function packCoverageRows(rawCases, keyIndex, qualityFor = null) {
  if (numericPacked(rawCases)) return { ...numericPacked(rawCases), qualities: qualityFor === null ? null : numericPacked(rawCases).qualities };
  let entryCount = 0;
  for (const row of rawCases) entryCount += row.row.length;
  const offsets = new Uint32Array(rawCases.length + 1);
  const ids = new Uint32Array(entryCount);
  const qualities = qualityFor === null ? null : new Uint32Array(entryCount);
  let position = 0;
  for (let caseIndex = 0; caseIndex < rawCases.length; caseIndex += 1) {
    offsets[caseIndex] = position;
    const row = rawCases[caseIndex];
    for (const key of row.row) {
      ids[position] = keyIndex.get(key);
      if (qualities) {
        qualities[position] = requirePositiveQuality(qualityFor(key, row.caseId), {
          key,
          caseId: row.caseId,
        });
      }
      position += 1;
    }
  }
  offsets[rawCases.length] = position;
  return { caseCount: rawCases.length, entryCount, offsets, ids, qualities };
}

// Best chosen quality of every original row, ascending; null when a row has no chosen candidate.
export function computeQualityVectorCsr({ offsets, ids, qualities }, chosen) {
  const qualityVector = [];
  for (let row = 0; row < offsets.length - 1; row++) {
    let best = 0;
    for (let e = offsets[row]; e < offsets[row + 1]; e++) if (chosen.has(ids[e])) best = Math.max(best, qualities[e]);
    if (!best) return null;
    qualityVector.push(best);
  }
  return qualityVector.sort((a, b) => a - b);
}

export function validateCoverWitnessCsr(payload, result) {
  const { keys, count } = payload;
  if (result?.completed !== true || result.count !== count || !Array.isArray(result.keys) ||
      result.keys.length !== count || new Set(result.keys).size !== count) throw new Error('invalid cover witness size');
  const index = new Map(keys.map((key, id) => [key, id]));
  const chosen = new Set(result.keys.map(key => {
    if (!index.has(key)) throw new Error('unknown cover candidate');
    return index.get(key);
  }));
  const qualityVector = computeQualityVectorCsr(payload, chosen);
  if (!qualityVector) throw new Error('cover witness misses original row');
  if (!Array.isArray(result.qualityVector) || result.qualityVector.length !== qualityVector.length ||
      qualityVector.some((q, i) => q !== result.qualityVector[i])) throw new Error('cover original-row weighted quality mismatch');
  return { ...result, keys: [...chosen].sort((a, b) => a - b).map(id => keys[id]), qualityVector };
}

// The owner must remain alive until close(). Store pointers, never memory views:
// allocating another buffer or running the solver may grow WASM memory.
export function allocateWasmU32Buffers(owner, arrays) {
  const pointers = {};
  const entries = Object.entries(arrays);
  const allocated = [];
  const close = () => {
    while (allocated.length) {
      const [name, length] = allocated.pop();
      owner.e.wasm_dealloc_u32(pointers[name], length);
    }
  };
  try {
    for (const [name, values] of entries) {
      const pointer = wasmU32(owner.e.wasm_alloc_u32(values.length));
      pointers[name] = pointer;
      allocated.push([name, values.length]);
      if (values.length) new Uint32Array(owner.e.memory.buffer, pointer, values.length).set(values);
    }
    return { pointers, close };
  } catch (error) {
    close();
    throw error;
  }
}

export function withWasmU32Buffers(owner, arrays, callback) {
  const buffers = allocateWasmU32Buffers(owner, arrays);
  try {
    return callback(buffers.pointers);
  } finally {
    buffers.close();
  }
}

// Human-friendliness v1 is produced by the structural Rust enumerator:
// orderCount = number of distinct piece-type placement orders that actually
// reach this solution under the concrete queue + Hold rules.
//
// For matrix minimals the same geometry can have a different orderCount in
// different queue cases, so quality is indexed by (caseId, solutionKey).

export function recordOrderCount(index, caseId, solution) {
  const key = solution?.key;
  if (typeof key !== 'string' || key.length === 0) {
    throw new Error(`playableOrderCount record is missing a solution key for ${String(caseId)}`);
  }
  const value = requirePositiveQuality(solution?.orderCount, {
    key,
    caseId,
    label: 'playableOrderCount',
  });
  let byKey = index.get(caseId);
  if (!byKey) {
    byKey = new Map();
    index.set(caseId, byKey);
  }
  const previous = byKey.get(key);
  if (previous === undefined || value > previous) byKey.set(key, value);
}

export function makeOrderCountQuality(index) {
  let cachedCaseId;
  let cachedByKey;
  return (key, caseId) => {
    if (caseId !== cachedCaseId) {
      cachedCaseId = caseId;
      cachedByKey = index.get(caseId);
    }
    const value = cachedByKey?.get(key);
    if (value === undefined) {
      throw new Error(`missing playableOrderCount for covered edge ${String(caseId)} / ${String(key)}`);
    }
    return requirePositiveQuality(value, { key, caseId, label: 'playableOrderCount' });
  };
}

export function orderMinimalKeysByCoverage(keys, coverage, countForKey) {
  const rows = keys.map((key) => {
    if (countForKey) return { key, coverageCount: countForKey(key) };
    let coverageCount = 0;
    for (const set of coverage.values()) if (set.has(key)) coverageCount += 1;
    return { key, coverageCount };
  });
  rows.sort((left, right) =>
    right.coverageCount - left.coverageCount || compareStableKeys(left.key, right.key));
  return {
    keys: rows.map((row) => row.key),
    coverageCounts: rows.map((row) => row.coverageCount),
  };
}

export function prepareCoverageMatrix(coverage, qualityFor = null) {
  assertQualityProvider(qualityFor);
  if (qualityFor !== null && numericPrepared(coverage)) return numericPrepared(coverage);
  const rawCases = [];
  const keySet = new Set();
  for (const [caseId, solutions] of coverage) {
    if (!solutions?.size) continue;
    const row = [...solutions];
    for (const key of row) keySet.add(key);
    rawCases.push({ caseId, row });
  }
  const keys = [...keySet].sort();
  const keyIndex = new Map(keys.map((key, index) => [key, index]));
  const cases = new Array(rawCases.length);
  const sizeCases = new Array(rawCases.length);
  let entryCount = 0;
  let maxQuality = 0;
  for (let caseIndex = 0; caseIndex < rawCases.length; caseIndex += 1) {
    const raw = rawCases[caseIndex];
    // `coverage` rows are Sets, so key IDs are already unique. Avoid rebuilding
    // every row through a Map + sort just to deduplicate it again.
    const entries = new Array(raw.row.length);
    const ids = new Array(raw.row.length);
    let position = 0;
    for (const key of raw.row) {
      const id = keyIndex.get(key);
      const quality = qualityFor === null
        ? 0
        : requirePositiveQuality(qualityFor(key, raw.caseId), { key, caseId: raw.caseId });
      ids[position] = id;
      entries[position] = [id, quality];
      position += 1;
      if (quality > maxQuality) maxQuality = quality;
    }
    entryCount += entries.length;
    cases[caseIndex] = entries;
    sizeCases[caseIndex] = ids;
  }
  return { keys, cases, sizeCases, entryCount, maxQuality };
}

export function buildCoverResult(result, fields, { size, requestedSizeSolver, kernelStats } = {}) {
  return {
    ...result, qualityProven: true,
    sizeRequested: requestedSizeSolver, sizeResolved: size?.backend, kernelStats,
    ...(size ? { sizeSearchedStates: size.searchedStates ?? 0 } : {}),
    ...fields,
  };
}
