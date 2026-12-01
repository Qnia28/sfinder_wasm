import { compareStableKeys } from './stable-key.mjs';
import { prepareSaveCase, compileMinimalsSaveFilter, savedMultiplicityCodePrepared } from './saves.mjs';
import { createNumericCoverageFromCsr } from './numeric-cover-data.mjs';
import { compactGeometry } from './compact-geometry.mjs';
import { requirePositiveQuality } from './quality-contract.mjs';

export function collectCompactMinimals(compact, cases, wantedSave) {
  const { count, offsets, caseIds, qualities } = compact;
  const geometry = compactGeometry(compact);
  const allKeys = geometry.keys;
  const matches = compileMinimalsSaveFilter(wantedSave);
  const saveCases = matches && cases.map(entry => prepareSaveCase(entry.queue, entry.lastBag));
  const caseTotal = cases.length;

  const rowOfCase = new Int32Array(caseTotal).fill(-1);
  const orderedCases = new Uint32Array(caseTotal);
  const rowLengths = new Uint32Array(caseTotal);
  const activeSol = new Uint8Array(count);
  const keepBits = matches ? new Uint8Array((caseIds.length + 7) >>> 3) : null;

  let activeRowCount = 0;
  let totalEdges = 0;
  let maxQuality = 0;
  const u32Qualities = qualities instanceof Uint32Array;
  const u32Len = u32Qualities ? qualities.length : 0;

  for (let si = 0; si < count; si += 1) {
    const start = offsets[si];
    const end = offsets[si + 1];
    if (start === end) continue;
    const usage = matches ? geometry.usage(si) : null;
    let solActive = 0;
    for (let ei = start; ei < end; ei += 1) {
      const ci = caseIds[ei];
      if (!cases[ci]) throw new Error(`invalid compact case ${ci}`);
      if (matches) {
        if (!matches(savedMultiplicityCodePrepared(saveCases[ci], usage))) continue;
        keepBits[ei >>> 3] |= 1 << (ei & 7);
      }
      const q = qualities[ei];
      if (u32Qualities && ei < u32Len) {
        if (q === 0) requirePositiveQuality(q, { key: allKeys[si], caseId: cases[ci].caseId });
      } else {
        requirePositiveQuality(q, { key: allKeys[si], caseId: cases[ci].caseId });
      }
      let r = rowOfCase[ci];
      if (r < 0) {
        r = activeRowCount++;
        rowOfCase[ci] = r;
        orderedCases[r] = ci;
      }
      rowLengths[r] += 1;
      solActive = 1;
      totalEdges += 1;
      if (q > maxQuality) maxQuality = q;
    }
    if (solActive) activeSol[si] = 1;
  }

  const activeIds = [];
  for (let si = 0; si < count; si += 1) if (activeSol[si]) activeIds.push(si);
  activeIds.sort((a, b) => compareStableKeys(allKeys[a], allKeys[b]));

  const activeSolCount = activeIds.length;
  const keys = new Array(activeSolCount);
  const solRank = new Int32Array(count).fill(-1);
  for (let rank = 0; rank < activeSolCount; rank += 1) {
    const si = activeIds[rank];
    keys[rank] = allKeys[si];
    solRank[si] = rank;
  }

  const orderedCaseIds = new Array(activeRowCount);
  const outOffsets = new Uint32Array(activeRowCount + 1);
  const writePos = new Uint32Array(activeRowCount);
  let pos = 0;
  for (let r = 0; r < activeRowCount; r += 1) {
    orderedCaseIds[r] = cases[orderedCases[r]].caseId;
    outOffsets[r] = pos;
    writePos[r] = pos;
    pos += rowLengths[r];
  }
  outOffsets[activeRowCount] = pos;

  const outIds = new Uint32Array(totalEdges);
  const outQualities = new Uint32Array(totalEdges);
  const coverageCounts = new Uint32Array(activeSolCount);

  if (keepBits) {
    for (let si = 0; si < count; si += 1) {
      const mapped = solRank[si];
      if (mapped < 0) continue;
      let cov = 0;
      for (let ei = offsets[si], end = offsets[si + 1]; ei < end; ei += 1) {
        if ((keepBits[ei >>> 3] & (1 << (ei & 7))) === 0) continue;
        const wp = writePos[rowOfCase[caseIds[ei]]]++;
        outIds[wp] = mapped;
        outQualities[wp] = qualities[ei];
        cov += 1;
      }
      coverageCounts[mapped] = cov;
    }
  } else {
    for (let si = 0; si < count; si += 1) {
      const mapped = solRank[si];
      if (mapped < 0) continue;
      const start = offsets[si], end = offsets[si + 1];
      coverageCounts[mapped] = end - start;
      for (let ei = start; ei < end; ei += 1) {
        const wp = writePos[rowOfCase[caseIds[ei]]]++;
        outIds[wp] = mapped;
        outQualities[wp] = qualities[ei];
      }
    }
  }

  const { coverage, qualityIndex, coverageCount } = createNumericCoverageFromCsr({
    keys,
    orderedCaseIds,
    offsets: outOffsets,
    ids: outIds,
    qualities: outQualities,
    coverageCounts,
    maxQuality,
  });
  return { coverage, qualityIndex, coverageCount, byKey: geometry.byKey };
}
