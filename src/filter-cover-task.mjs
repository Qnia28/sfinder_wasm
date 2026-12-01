import { coverageUniverse, packCoverageRows } from './pc-wasm-cover-matrix.mjs';
import { createNumericCoverageFromCsr } from './numeric-cover-data.mjs';
import { minimumCoverAdaptiveAsync } from './min-cover-adaptive.mjs';
import { primaryRequest } from './primary-backend.mjs';

// Called only when a slot is ready. Never transfer the request owner's CSR.
export function packFilterTask(coverage, qualityFor, options = {}) {
  const { keys, keyIndex, rawCases } = coverageUniverse(coverage);
  const packed = packCoverageRows(rawCases, keyIndex, qualityFor);
  return {
    keys: keys.slice(), caseIds: rawCases.map(row => row.caseId),
    offsets: packed.offsets.slice(), ids: packed.ids.slice(), qualities: packed.qualities?.slice() ?? null,
    options: {
      primary: primaryRequest(options), exactQuality: options.exactQuality ?? 'true',
      fastStateBudget: options.fastStateBudget,
      fastPolicy: options.fastPolicy, fastPreviewBudget: options.fastPreviewBudget,
      fastGraceBudget: options.fastGraceBudget, fastDiagnostics: options.fastDiagnostics,
      tinyExactMaxCandidates: options.tinyExactMaxCandidates ?? 48,
      primaryProof: options.primaryProof ?? 'standard',
      secondary: options.secondary ?? 'auto',
    },
  };
}

export function restoreFilterTask(payload) {
  const { keys, caseIds, offsets, ids, qualities } = payload;
  if (!Array.isArray(keys) || keys.some((key, i) => typeof key !== 'string' || (i && keys[i - 1] >= key))
      || !(offsets instanceof Uint32Array) || !(ids instanceof Uint32Array)
      || !offsets.length || offsets[0] !== 0 || offsets.at(-1) !== ids.length
      || !Array.isArray(caseIds) || caseIds.length !== offsets.length - 1
      || new Set(caseIds).size !== caseIds.length
      || (qualities !== null && (!(qualities instanceof Uint32Array) || qualities.length !== ids.length))) {
    throw new Error('invalid filter matrix payload');
  }

  const keyCount = keys.length;
  const caseCount = caseIds.length;
  const seenStamp = new Uint32Array(keyCount);
  const coverageCounts = new Uint32Array(keyCount);
  const resolvedQualities = qualities === null ? new Uint32Array(ids.length).fill(1) : qualities;
  let activeCount = 0;
  let maxQuality = 0;

  for (let row = 0; row < caseCount; row += 1) {
    const start = offsets[row];
    const end = offsets[row + 1];
    if (start >= end || end > ids.length) throw new Error('invalid filter row offsets');
    const stamp = row + 1;
    for (let edge = start; edge < end; edge += 1) {
      const id = ids[edge];
      const quality = resolvedQualities[edge];
      if (id >= keyCount || seenStamp[id] === stamp || !quality) throw new Error('invalid filter matrix edge');
      seenStamp[id] = stamp;
      if (coverageCounts[id]++ === 0) activeCount += 1;
      if (quality > maxQuality) maxQuality = quality;
    }
  }

  let viewKeys = keys;
  let viewIds = ids;
  let viewCounts = coverageCounts;
  if (activeCount < keyCount) {
    viewKeys = new Array(activeCount);
    viewCounts = new Uint32Array(activeCount);
    const remap = new Int32Array(keyCount).fill(-1);
    let next = 0;
    for (let id = 0; id < keyCount; id += 1) {
      if (coverageCounts[id] > 0) {
        viewKeys[next] = keys[id];
        viewCounts[next] = coverageCounts[id];
        remap[id] = next++;
      }
    }
    viewIds = new Uint32Array(ids.length);
    for (let i = 0; i < ids.length; i += 1) viewIds[i] = remap[ids[i]];
  }

  // Includes real primaryCases AND quality cases, unlike the secondary-only worker.
  const view = createNumericCoverageFromCsr({
    keys: viewKeys,
    orderedCaseIds: caseIds,
    offsets,
    ids: viewIds,
    qualities: resolvedQualities,
    coverageCounts: viewCounts,
    maxQuality,
  });
  return { ...view, qualityFor: qualities === null ? null : (key, caseId) => view.qualityIndex.get(caseId)?.get(key) };
}

export async function solveFilterTask(payload, solver, signal) {
  signal?.throwIfAborted();
  const { coverage, qualityFor } = restoreFilterTask(payload);
  const result = await minimumCoverAdaptiveAsync(coverage, { ...payload.options, solver, qualityFor, signal });
  signal?.throwIfAborted();
  return result;
}
