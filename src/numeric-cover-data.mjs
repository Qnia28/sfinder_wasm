import { compareStableKeys } from './stable-key.mjs';

// Request-owned numeric matrix metadata. Weak keys cannot retain a completed request.
const matrices = new WeakMap();
const packedRows = new WeakMap();

export function registerNumericCoverage(coverage, prepared, packed) {
  matrices.set(coverage, prepared);
  packedRows.set(prepared, packed);
  packedRows.set(prepared.rawCases, packed);
  const desc = Object.getOwnPropertyDescriptor(prepared, 'primaryCases');
  if (desc && !desc.get && prepared.primaryCases) packedRows.set(prepared.primaryCases, packed);
}

export const numericPrepared = coverage => matrices.get(coverage);
export const numericPacked = rows => packedRows.get(rows);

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
  let cachedPrimaryCases = null;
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
    get primaryCases() {
      if (!cachedPrimaryCases) {
        cachedPrimaryCases = new Array(caseCount);
        for (let ci = 0; ci < caseCount; ci += 1) {
          const start = offsets[ci], end = offsets[ci + 1], len = end - start;
          const row = new Array(len);
          for (let k = 0; k < len; k += 1) row[k] = ids[start + k];
          cachedPrimaryCases[ci] = row;
        }
        packedRows.set(cachedPrimaryCases, packed);
      }
      return cachedPrimaryCases;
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

// rows retain caller-defined case and edge order; only candidate IDs are sorted.
// This avoids rebuilding string Sets and repacking the same matrix at each solver boundary.
export function createNumericCoverage(allKeys, rows, cases) {
  const seen = new Uint8Array(allKeys.length);
  const activeIds = [];
  let entryCount = 0;
  for (const row of rows.values()) {
    entryCount += row.length;
    for (let i = 0; i < row.length; i += 1) {
      const id = row[i][0];
      if (!seen[id]) { seen[id] = 1; activeIds.push(id); }
    }
  }
  activeIds.sort((a, b) => compareStableKeys(allKeys[a], allKeys[b]));
  const keys = new Array(activeIds.length);
  const idMap = new Int32Array(allKeys.length).fill(-1);
  for (let i = 0; i < activeIds.length; i += 1) {
    const orig = activeIds[i];
    keys[i] = allKeys[orig];
    idMap[orig] = i;
  }

  const caseCount = rows.size;
  const orderedCaseIds = new Array(caseCount);
  const offsets = new Uint32Array(caseCount + 1);
  const ids = new Uint32Array(entryCount);
  const qualities = new Uint32Array(entryCount);
  const coverageCounts = new Uint32Array(keys.length);
  let rowIndex = 0;
  let position = 0;
  let maxQuality = 0;
  for (const [ci, row] of rows) {
    orderedCaseIds[rowIndex] = cases[ci].caseId;
    offsets[rowIndex] = position;
    for (let i = 0; i < row.length; i += 1) {
      const mapped = idMap[row[i][0]];
      const q = row[i][1];
      ids[position] = mapped;
      qualities[position] = q;
      position += 1;
      if (q > maxQuality) maxQuality = q;
      coverageCounts[mapped] += 1;
    }
    rowIndex += 1;
  }
  offsets[caseCount] = position;

  return createNumericCoverageFromCsr({
    keys,
    orderedCaseIds,
    offsets,
    ids,
    qualities,
    coverageCounts,
    maxQuality,
  });
}
