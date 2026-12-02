import { compareStableKeys } from './stable-key.mjs';
import { prepareSaveCase, compileMinimalsFastSaveFilter, savedMultiplicityCodePrepared } from './saves.mjs';
import { createNumericCoverageFromCsr } from './numeric-cover-data.mjs';
import { compactGeometry } from './compact-geometry.mjs';
import { requirePositiveQuality } from './quality-contract.mjs';
import { TETRIS_DISPLAY_ORDER } from './piece-order.mjs';

const DISPLAY_CHAR_INDEX = new Int8Array(128).fill(-1);
for (let i = 0; i < TETRIS_DISPLAY_ORDER.length; i += 1) {
  DISPLAY_CHAR_INDEX[TETRIS_DISPLAY_ORDER.charCodeAt(i)] = i;
}
const BASE_MASK_TO_NIBBLES = new Uint32Array(128);
for (let mask = 0; mask < 128; mask += 1) {
  let nibbles = 0;
  for (let i = 0; i < 7; i += 1) {
    if (mask & (1 << i)) nibbles |= 1 << (i * 4);
  }
  BASE_MASK_TO_NIBBLES[mask] = nibbles;
}

function prepareCompactSaveArrays(cases) {
  const count = cases.length;
  const baseSavedMasks = new Uint8Array(count);
  const packedQueueCounts = new Uint32Array(count);
  const bagMaskCache = new Map();
  let overflowAny = false;
  for (let ci = 0; ci < count; ci += 1) {
    const entry = cases[ci];
    const lastBag = entry.lastBag;
    if (!lastBag?.pieces) return null;
    let bagMask = bagMaskCache.get(lastBag);
    if (bagMask === undefined) {
      bagMask = 0;
      for (const piece of lastBag.pieces) {
        const code = piece.charCodeAt(0);
        const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
        if (oi >= 0) bagMask |= 1 << oi;
      }
      bagMaskCache.set(lastBag, bagMask);
    }
    const queue = entry.queue;
    if (typeof queue !== 'string') return null;
    const len = queue.length;
    const drawCount = lastBag.drawCount;
    const start = drawCount === 0 ? 0 : (len > drawCount ? len - drawCount : 0);
    let drawnMask = 0;
    for (let k = start; k < len; k += 1) {
      const code = queue.charCodeAt(k);
      const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
      if (oi >= 0) drawnMask |= 1 << oi;
    }
    baseSavedMasks[ci] = bagMask & ~drawnMask;
    let packed = 0;
    let overflow = false;
    for (let k = 0; k < len; k += 1) {
      const code = queue.charCodeAt(k);
      const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
      if (oi >= 0) {
        const shift = oi << 2;
        if (((packed >>> shift) & 15) >= 7) { overflow = true; break; }
        packed += 1 << shift;
      }
    }
    if (overflow) {
      overflowAny = true;
      packedQueueCounts[ci] = 0x80000000;
    } else {
      packedQueueCounts[ci] = packed;
    }
  }
  return { baseSavedMasks, packedQueueCounts, overflowAny };
}

function savedCodeSwar(qPacked, baseSavedMask, uPacked) {
  if ((((qPacked | 0x08888888) - uPacked) & 0x08888888) !== 0x08888888) return null;
  const totalNibbles = (qPacked - uPacked) + BASE_MASK_TO_NIBBLES[baseSavedMask];
  if ((totalNibbles & 0x08888888) !== 0) return null;
  return (totalNibbles & 7)
    | (((totalNibbles >>> 4) & 7) << 3)
    | (((totalNibbles >>> 8) & 7) << 6)
    | (((totalNibbles >>> 12) & 7) << 9)
    | (((totalNibbles >>> 16) & 7) << 12)
    | (((totalNibbles >>> 20) & 7) << 15)
    | (((totalNibbles >>> 24) & 7) << 18);
}

export function collectCompactMinimals(compact, cases, wantedSave) {
  const { count, offsets, caseIds, qualities } = compact;
  const geometry = compactGeometry(compact);
  const allKeys = geometry.keys;
  const matches = compileMinimalsFastSaveFilter(wantedSave);
  const swarSave = matches ? prepareCompactSaveArrays(cases) : null;
  let saveCases = matches && !swarSave ? cases.map(entry => prepareSaveCase(entry.queue, entry.lastBag)) : null;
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
    const uPacked = matches && swarSave ? geometry.usagePacked(si) : 0;
    const usageHigh = (uPacked & 0x08888888) !== 0;
    let usage = matches && (!swarSave || usageHigh) ? geometry.usage(si) : null;
    let solActive = 0;
    for (let ei = start; ei < end; ei += 1) {
      const ci = caseIds[ei];
      if (!cases[ci]) throw new Error(`invalid compact case ${ci}`);
      if (matches) {
        let code = null;
        if (swarSave && !usageHigh) {
          const qPacked = swarSave.packedQueueCounts[ci];
          if ((qPacked & 0x80000000) === 0) {
            code = savedCodeSwar(qPacked, swarSave.baseSavedMasks[ci], uPacked);
          }
        }
        if (code === null) {
          if (!saveCases) saveCases = cases.map(entry => prepareSaveCase(entry.queue, entry.lastBag));
          if (!usage) usage = geometry.usage(si);
          code = savedMultiplicityCodePrepared(saveCases[ci], usage);
        }
        if (!matches(code)) continue;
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
