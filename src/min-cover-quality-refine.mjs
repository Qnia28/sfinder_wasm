import { numericPacked } from './numeric-cover-data.mjs';

// base and (x, y) are sorted and disjoint. Compare the merged IDs without
// allocating/sorting a candidate selection for every equal-quality pair.
function mergedIdsLess(base, x, y, other) {
  let bi = 0; let added = 0;
  for (let i = 0; i < other.length; i += 1) {
    const next = added === 0 ? x : added === 1 ? y : Infinity;
    const id = bi < base.length && base[bi] < next ? base[bi++] : (added++, next);
    if (id !== other[i]) return id < other[i];
  }
  return false;
}

function compareHistograms(a, b, len) {
  for (let q = 0; q < len; q += 1) {
    const av = a[q];
    const bv = b[q];
    if (av !== bv) return av < bv ? 1 : -1;
  }
  return 0;
}

function sortAndDedupRow(ids, quals, len) {
  if (len <= 1) return len;
  if (len <= 24) {
    for (let i = 1; i < len; i += 1) {
      const id = ids[i], q = quals[i];
      let j = i - 1;
      while (j >= 0 && ids[j] > id) {
        ids[j + 1] = ids[j];
        quals[j + 1] = quals[j];
        j -= 1;
      }
      ids[j + 1] = id;
      quals[j + 1] = q;
    }
  } else {
    const stackLo = [0];
    const stackHi = [len - 1];
    while (stackLo.length) {
      const lo = stackLo.pop();
      const hi = stackHi.pop();
      if (hi - lo <= 16) {
        for (let i = lo + 1; i <= hi; i += 1) {
          const id = ids[i], q = quals[i];
          let j = i - 1;
          while (j >= lo && ids[j] > id) {
            ids[j + 1] = ids[j];
            quals[j + 1] = quals[j];
            j -= 1;
          }
          ids[j + 1] = id;
          quals[j + 1] = q;
        }
        continue;
      }
      const pivot = ids[(lo + hi) >>> 1];
      let i = lo, j = hi;
      while (i <= j) {
        while (ids[i] < pivot) i += 1;
        while (ids[j] > pivot) j -= 1;
        if (i <= j) {
          const tid = ids[i]; ids[i] = ids[j]; ids[j] = tid;
          const tq = quals[i]; quals[i] = quals[j]; quals[j] = tq;
          i += 1; j -= 1;
        }
      }
      if (lo < j) { stackLo.push(lo); stackHi.push(j); }
      if (i < hi) { stackLo.push(i); stackHi.push(hi); }
    }
  }
  let write = 0;
  for (let read = 0; read < len; read += 1) {
    const id = ids[read], q = quals[read];
    if (write > 0 && ids[write - 1] === id) {
      if (q > quals[write - 1]) quals[write - 1] = q;
    } else {
      ids[write] = id;
      quals[write] = q;
      write += 1;
    }
  }
  return write;
}

function buildUniqueRowsAndRanks(prepared, solutionCount) {
  const packed = numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null);
  let inRowCount, inOffsets, inIds, inQuals, totalInEdges;

  if (packed && packed.qualities) {
    inRowCount = packed.caseCount;
    inOffsets = packed.offsets;
    inIds = packed.ids;
    inQuals = packed.qualities;
    totalInEdges = packed.entryCount;
  } else {
    const cases = prepared.cases;
    inRowCount = cases.length;
    totalInEdges = 0;
    for (let r = 0; r < inRowCount; r += 1) totalInEdges += cases[r].length;
    inOffsets = new Uint32Array(inRowCount + 1);
    inIds = new Uint32Array(totalInEdges);
    inQuals = new Uint32Array(totalInEdges);
    let pos = 0;
    for (let r = 0; r < inRowCount; r += 1) {
      inOffsets[r] = pos;
      const row = cases[r];
      for (let i = 0; i < row.length; i += 1) {
        inIds[pos] = row[i][0];
        inQuals[pos] = row[i][1] >>> 0;
        pos += 1;
      }
    }
    inOffsets[inRowCount] = pos;
  }

  const dedup = inRowCount >= 128;
  const rowOffsets = new Uint32Array(inRowCount + 1);
  const rowIds = new Uint32Array(totalInEdges);
  const rowQuals = new Uint32Array(totalInEdges);
  const weights = new Uint32Array(inRowCount);
  const tmpIds = new Uint32Array(Math.max(16, solutionCount));
  const tmpQuals = new Uint32Array(Math.max(16, solutionCount));

  let tableMask = 0;
  let buckets = null;
  let rowHash2 = null;
  if (dedup) {
    let tableSize = 256;
    while (tableSize < inRowCount * 2) tableSize <<= 1;
    tableMask = tableSize - 1;
    buckets = new Int32Array(tableSize).fill(-1);
    rowHash2 = new Uint32Array(inRowCount);
  }

  let uniqueCount = 0;
  let uniqueEdges = 0;
  let maxQuality = 0;

  for (let r = 0; r < inRowCount; r += 1) {
    const start = inOffsets[r], end = inOffsets[r + 1];
    let len = end - start;
    if (len > tmpIds.length) {
      // Defensive growth only if a malformed test row has duplicate entries > solutionCount.
      const biggerIds = new Uint32Array(len);
      const biggerQuals = new Uint32Array(len);
      for (let i = 0; i < len; i += 1) { biggerIds[i] = inIds[start + i]; biggerQuals[i] = inQuals[start + i]; }
      len = sortAndDedupRow(biggerIds, biggerQuals, len);
      for (let i = 0; i < len; i += 1) { tmpIds[i] = biggerIds[i]; tmpQuals[i] = biggerQuals[i]; }
    } else {
      for (let i = 0; i < len; i += 1) { tmpIds[i] = inIds[start + i]; tmpQuals[i] = inQuals[start + i]; }
      len = sortAndDedupRow(tmpIds, tmpQuals, len);
    }

    if (dedup) {
      let h1 = (2166136261 ^ len) >>> 0;
      let h2 = (0x9e3779b9 ^ len) >>> 0;
      for (let i = 0; i < len; i += 1) {
        const id = tmpIds[i], q = tmpQuals[i];
        h1 = Math.imul(h1 ^ id, 16777619) >>> 0;
        h1 = Math.imul(h1 ^ q, 16777619) >>> 0;
        h2 = Math.imul(h2 ^ ((q + 0x9e3779b9) >>> 0), 0x85ebca6b) >>> 0;
        h2 = Math.imul(h2 ^ ((id + 0xc2b2ae35) >>> 0), 0xc2b2ae35) >>> 0;
      }
      let slot = h1 & tableMask;
      let matched = -1;
      while (true) {
        const existing = buckets[slot];
        if (existing < 0) break;
        if (rowHash2[existing] === h2) {
          const eStart = rowOffsets[existing];
          const eLen = rowOffsets[existing + 1] - eStart;
          if (eLen === len) {
            let same = true;
            for (let i = 0; i < len; i += 1) {
              if (rowIds[eStart + i] !== tmpIds[i] || rowQuals[eStart + i] !== tmpQuals[i]) {
                same = false; break;
              }
            }
            if (same) { matched = existing; break; }
          }
        }
        slot = (slot + 1) & tableMask;
      }
      if (matched >= 0) {
        weights[matched] += 1;
        continue;
      }
      buckets[slot] = uniqueCount;
      rowHash2[uniqueCount] = h2;
    }

    rowOffsets[uniqueCount] = uniqueEdges;
    for (let i = 0; i < len; i += 1) {
      const q = tmpQuals[i];
      rowIds[uniqueEdges] = tmpIds[i];
      rowQuals[uniqueEdges] = q;
      uniqueEdges += 1;
      if (q > maxQuality) maxQuality = q;
    }
    weights[uniqueCount] = 1;
    uniqueCount += 1;
    rowOffsets[uniqueCount] = uniqueEdges;
  }

  // Build sorted unique quality values (with 0 always at rank 0) and convert rowQuals in-place to ranks.
  let qualityValues;
  if (maxQuality <= 65536) {
    const present = new Uint8Array(maxQuality + 1);
    present[0] = 1;
    for (let e = 0; e < uniqueEdges; e += 1) present[rowQuals[e]] = 1;
    let rankCount = 0;
    for (let q = 0; q <= maxQuality; q += 1) if (present[q]) rankCount += 1;
    qualityValues = new Uint32Array(rankCount);
    const rankLut = new Uint32Array(maxQuality + 1);
    let rank = 0;
    for (let q = 0; q <= maxQuality; q += 1) {
      if (present[q]) {
        qualityValues[rank] = q;
        rankLut[q] = rank;
        rank += 1;
      }
    }
    for (let e = 0; e < uniqueEdges; e += 1) rowQuals[e] = rankLut[rowQuals[e]];
  } else {
    const raw = new Uint32Array(uniqueEdges + 1);
    raw[0] = 0;
    raw.set(rowQuals.subarray(0, uniqueEdges), 1);
    raw.sort();
    let write = 1;
    for (let read = 1; read < raw.length; read += 1) {
      if (raw[read] !== raw[write - 1]) raw[write++] = raw[read];
    }
    qualityValues = raw.subarray(0, write);
    const rankOf = new Map();
    for (let r = 0; r < write; r += 1) rankOf.set(qualityValues[r], r);
    for (let e = 0; e < uniqueEdges; e += 1) rowQuals[e] = rankOf.get(rowQuals[e]);
  }

  // Transpose unique rows into candidate-indexed sparse CSR + mark forced candidates.
  const candDeg = new Uint32Array(solutionCount);
  const forced = new Uint8Array(solutionCount);
  for (let ci = 0; ci < uniqueCount; ci += 1) {
    const start = rowOffsets[ci], end = rowOffsets[ci + 1];
    if (end - start === 1) forced[rowIds[start]] = 1;
    for (let e = start; e < end; e += 1) candDeg[rowIds[e]] += 1;
  }
  const candOffsets = new Uint32Array(solutionCount + 1);
  const candWrite = new Uint32Array(solutionCount);
  let pos = 0;
  for (let id = 0; id < solutionCount; id += 1) {
    candOffsets[id] = pos;
    candWrite[id] = pos;
    pos += candDeg[id];
  }
  candOffsets[solutionCount] = pos;

  const candCases = new Uint32Array(uniqueEdges);
  const candRanks = new Uint32Array(uniqueEdges);
  for (let ci = 0; ci < uniqueCount; ci += 1) {
    for (let e = rowOffsets[ci], end = rowOffsets[ci + 1]; e < end; e += 1) {
      const id = rowIds[e];
      const wp = candWrite[id]++;
      candCases[wp] = ci;
      candRanks[wp] = rowQuals[e];
    }
  }

  return {
    caseCount: uniqueCount,
    rowOffsets: rowOffsets.subarray(0, uniqueCount + 1),
    rowIds: rowIds.subarray(0, uniqueEdges),
    weights: weights.subarray(0, uniqueCount),
    qualityValues,
    candOffsets,
    candCases,
    candRanks,
    forced,
  };
}

function selectedQualityHistogram(selected, candOffsets, candCases, candRanks, caseCount, rankCount, weights) {
  const best = new Uint32Array(caseCount);
  for (let i = 0; i < selected.length; i += 1) {
    const id = selected[i];
    for (let p = candOffsets[id], end = candOffsets[id + 1]; p < end; p += 1) {
      const ci = candCases[p], q = candRanks[p];
      if (q > best[ci]) best[ci] = q;
    }
  }
  const histogram = new Uint32Array(rankCount);
  for (let ci = 0; ci < caseCount; ci += 1) histogram[best[ci]] += weights[ci];
  return histogram;
}

function histogramVector(histogram, qualityValues) {
  let total = 0;
  for (let rank = 0; rank < histogram.length; rank += 1) total += histogram[rank];
  const out = new Array(total);
  let write = 0;
  for (let rank = 0; rank < histogram.length; rank += 1) {
    const q = qualityValues[rank];
    for (let n = histogram[rank]; n > 0; n -= 1) out[write++] = q;
  }
  return out;
}

// Deterministic 2-for-2 local refinement. Cardinality and full coverage remain
// exact; this pass only chooses a more human-friendly member of the proven
// minimum-cardinality family. The pass is deliberately bounded to local moves
// so hard matrices never re-enter an exponential exact quality enumeration.
export function refineMinimumCoverQuality(prepared, initialSelected, { maxPasses = 16 } = {}) {
  const solutionCount = prepared.keys.length;
  const {
    caseCount,
    rowOffsets,
    rowIds,
    weights,
    qualityValues,
    candOffsets,
    candCases,
    candRanks,
    forced,
  } = buildUniqueRowsAndRanks(prepared, solutionCount);

  const rankCount = qualityValues.length;
  if (initialSelected.length < 2 || !caseCount) {
    const selected = [...initialSelected].sort((a, b) => a - b);
    const histogram = selectedQualityHistogram(
      selected, candOffsets, candCases, candRanks, caseCount, rankCount, weights,
    );
    return { selected, qualityVector: histogramVector(histogram, qualityValues), passes: 0 };
  }

  let selected = [...initialSelected].sort((a, b) => a - b);
  let bestHistogram = selectedQualityHistogram(
    selected, candOffsets, candCases, candRanks, caseCount, rankCount, weights,
  );
  let passes = 0;

  const K = selected.length;
  const coverCount = new Uint32Array(caseCount);
  const selectedSet = new Uint8Array(solutionCount);
  const selectedSlot = new Int32Array(solutionCount).fill(-1);
  const top3Id = new Int32Array(caseCount * 3);
  const top3Q = new Uint32Array(caseCount * 3);
  const fullQuality = new Uint32Array(caseCount);
  const fullHistogram = new Uint32Array(rankCount);
  const ownedCounts = new Uint32Array(K);
  const ownedOffsets = new Uint32Array(K + 1);
  const ownedWrite = new Uint32Array(K);
  const ownedCases = new Uint32Array(caseCount);

  const baseQuality = new Uint32Array(caseCount);
  const baseHistogram = new Uint32Array(rankCount);
  const baseDirty = new Uint32Array(caseCount);
  const xHistogram = new Uint32Array(rankCount);
  const xDirtyCi = new Uint32Array(caseCount);
  const xDirtyPrev = new Uint32Array(caseCount);
  const histogram = new Uint32Array(rankCount);

  const abMark = new Uint32Array(caseCount);
  const missingBuf = new Uint32Array(caseCount);
  const uncoveredSeedBuf = new Uint32Array(caseCount);
  const contributes = new Uint32Array(solutionCount);
  const inPivot = new Uint32Array(solutionCount);
  const candidatesBuf = new Uint32Array(solutionCount);
  const pivotBuf = new Uint32Array(solutionCount);
  let missingMasks = new Uint32Array(0);
  let abToken = 0;
  let pairStamp = 0;

  for (; passes < maxPasses; passes += 1) {
    coverCount.fill(0);
    selectedSet.fill(0);
    selectedSlot.fill(-1);
    top3Id.fill(-1);
    top3Q.fill(0);

    // Build coverCount and sparse top-3 selected qualities per case in one pass.
    for (let si = 0; si < K; si += 1) {
      const id = selected[si];
      selectedSet[id] = 1;
      selectedSlot[id] = si;
      for (let p = candOffsets[id], end = candOffsets[id + 1]; p < end; p += 1) {
        const ci = candCases[p];
        coverCount[ci] += 1;
        const q = candRanks[p];
        const off = ci * 3;
        if (top3Id[off] === -1 || q > top3Q[off]) {
          top3Id[off + 2] = top3Id[off + 1]; top3Q[off + 2] = top3Q[off + 1];
          top3Id[off + 1] = top3Id[off];     top3Q[off + 1] = top3Q[off];
          top3Id[off] = id;                  top3Q[off] = q;
        } else if (top3Id[off + 1] === -1 || q > top3Q[off + 1]) {
          top3Id[off + 2] = top3Id[off + 1]; top3Q[off + 2] = top3Q[off + 1];
          top3Id[off + 1] = id;              top3Q[off + 1] = q;
        } else if (top3Id[off + 2] === -1 || q > top3Q[off + 2]) {
          top3Id[off + 2] = id;              top3Q[off + 2] = q;
        }
      }
    }

    // A proven minimum cover is irredundant. Keep the historical neighborhood
    // for nonminimal callers too: redundant seeds need the unpruned pair loop.
    let irredundant = true;
    let forcedAnchor = -1;
    for (let si = 0; si < K; si += 1) {
      const id = selected[si];
      if (forcedAnchor < 0 && forced[id]) forcedAnchor = id;
      if (irredundant) {
        let hasUnique = false;
        for (let p = candOffsets[id], end = candOffsets[id + 1]; p < end; p += 1) {
          if (coverCount[candCases[p]] === 1) { hasUnique = true; break; }
        }
        if (!hasUnique) irredundant = false;
      }
    }

    // Group cases by their top-1 owner in `selected` so each (a, b) pair updates
    // only the ~caseCount/K rows whose max quality can actually drop.
    fullHistogram.fill(0);
    ownedCounts.fill(0);
    let uncoveredSeedLen = 0;
    for (let ci = 0; ci < caseCount; ci += 1) {
      if (coverCount[ci] === 0) uncoveredSeedBuf[uncoveredSeedLen++] = ci;
      const off = ci * 3;
      const owner = top3Id[off];
      const q0 = owner === -1 ? 0 : top3Q[off];
      fullQuality[ci] = q0;
      baseQuality[ci] = q0;
      fullHistogram[q0] += weights[ci];
      if (owner !== -1) ownedCounts[selectedSlot[owner]] += 1;
    }
    let ownPos = 0;
    for (let si = 0; si < K; si += 1) {
      ownedOffsets[si] = ownPos;
      ownedWrite[si] = ownPos;
      ownPos += ownedCounts[si];
    }
    ownedOffsets[K] = ownPos;
    for (let ci = 0; ci < caseCount; ci += 1) {
      const owner = top3Id[ci * 3];
      if (owner !== -1) ownedCases[ownedWrite[selectedSlot[owner]]++] = ci;
    }

    let bestMove = false;
    let passHistogram = bestHistogram;
    let passSelected = selected;

    for (let ai = 0; ai < K; ai += 1) {
      const a = selected[ai];
      const aStart = candOffsets[a], aEnd = candOffsets[a + 1];
      const aForced = forced[a];

      for (let bi = ai + 1; bi < K; bi += 1) {
        const b = selected[bi];
        const bForced = forced[b];
        if (aForced && bForced) continue;
        if (irredundant && (aForced || bForced) && (aForced ? a : b) !== forcedAnchor) continue;

        // Sparsely find all cases left uncovered when removing {a, b}.
        abToken += 1;
        let missingLen = uncoveredSeedLen;
        for (let i = 0; i < uncoveredSeedLen; i += 1) missingBuf[i] = uncoveredSeedBuf[i];
        for (let p = aStart; p < aEnd; p += 1) {
          const ci = candCases[p], cc = coverCount[ci];
          if (cc === 1) missingBuf[missingLen++] = ci;
          else if (cc === 2) abMark[ci] = abToken;
        }
        for (let p = candOffsets[b], bEnd = candOffsets[b + 1]; p < bEnd; p += 1) {
          const ci = candCases[p], cc = coverCount[ci];
          if (cc === 1 || (cc === 2 && abMark[ci] === abToken)) missingBuf[missingLen++] = ci;
        }
        if (missingLen === 0) continue;

        const words = (missingLen + 31) >>> 5;
        const maskLength = solutionCount * words;
        if (missingMasks.length < maskLength) missingMasks = new Uint32Array(maskLength);
        pairStamp += 1;
        let candidateCount = 0;
        let pivotCi = -1;
        let pivotEligibleLen = 0x7fffffff;

        for (let mi = 0; mi < missingLen; mi += 1) {
          const ci = missingBuf[mi];
          const word = mi >>> 5;
          const bit = 1 << (mi & 31);
          let eligibleCount = 0;
          for (let e = rowOffsets[ci], eEnd = rowOffsets[ci + 1]; e < eEnd; e += 1) {
            const id = rowIds[e];
            if (selectedSet[id] && id !== a && id !== b) continue;
            eligibleCount += 1;
            const baseOff = id * words;
            if (contributes[id] !== pairStamp) {
              contributes[id] = pairStamp;
              candidatesBuf[candidateCount++] = id;
              for (let w = 0; w < words; w += 1) missingMasks[baseOff + w] = 0;
            }
            missingMasks[baseOff + word] |= bit;
          }
          if (eligibleCount < pivotEligibleLen) {
            pivotEligibleLen = eligibleCount;
            pivotCi = ci;
          }
        }
        if (pivotEligibleLen === 0) continue;

        let pivotLen = 0;
        for (let e = rowOffsets[pivotCi], eEnd = rowOffsets[pivotCi + 1]; e < eEnd; e += 1) {
          const id = rowIds[e];
          if (selectedSet[id] && id !== a && id !== b) continue;
          pivotBuf[pivotLen++] = id;
          inPivot[id] = pairStamp;
        }

        const lastMask = 0xffffffff >>> ((32 - (missingLen & 31)) & 31);
        let base = null;
        let baseReady = false;
        let baseDirtyLen = 0;

        for (let pi = 0; pi < pivotLen; pi += 1) {
          const x = pivotBuf[pi];
          const xm = x * words;
          let partnerCi = -1;
          let partnerLen = 0x7fffffff;
          for (let w = 0; w < words; w += 1) {
            const target = w === words - 1 ? lastMask : 0xffffffff;
            let unc = ((~missingMasks[xm + w]) & target) >>> 0;
            while (unc !== 0) {
              const lsb = (unc & -unc) >>> 0;
              const mi = (w << 5) + (31 - Math.clz32(lsb));
              const ci = missingBuf[mi];
              const rlen = rowOffsets[ci + 1] - rowOffsets[ci];
              if (rlen < partnerLen) { partnerLen = rlen; partnerCi = ci; }
              unc = (unc ^ lsb) >>> 0;
            }
          }

          let xReady = false;
          let xDirtyLen = 0;
          const mx0 = missingMasks[xm];
          const ySource = partnerCi >= 0 ? rowIds : candidatesBuf;
          const yStart = partnerCi >= 0 ? rowOffsets[partnerCi] : 0;
          const yEnd = partnerCi >= 0 ? rowOffsets[partnerCi + 1] : candidateCount;

          for (let yi = yStart; yi < yEnd; yi += 1) {
            const y = ySource[yi];
            if (y === x || contributes[y] !== pairStamp || (inPivot[y] === pairStamp && y < x)) continue;
            // Re-adding {a, b} is always a no-op against passHistogram / passSelected.
            if ((x === a && y === b) || (x === b && y === a)) continue;

            const ym = y * words;
            if (words === 1) {
              if (((mx0 | missingMasks[ym]) >>> 0) !== lastMask) continue;
            } else {
              if (((mx0 | missingMasks[ym]) >>> 0) !== 0xffffffff) continue;
              let coversMissing = true;
              for (let w = 1; w < words; w += 1) {
                const target = w === words - 1 ? lastMask : 0xffffffff;
                if (((missingMasks[xm + w] | missingMasks[ym + w]) >>> 0) !== target) {
                  coversMissing = false; break;
                }
              }
              if (!coversMissing) continue;
            }

            if (!baseReady) {
              baseHistogram.set(fullHistogram);
              for (let oi = ownedOffsets[ai], oend = ownedOffsets[ai + 1]; oi < oend; oi += 1) {
                const ci = ownedCases[oi];
                const off = ci * 3;
                const id1 = top3Id[off + 1];
                let newQ = 0;
                if (id1 !== -1) {
                  if (id1 !== a && id1 !== b) newQ = top3Q[off + 1];
                  else {
                    const id2 = top3Id[off + 2];
                    if (id2 !== -1 && id2 !== a && id2 !== b) newQ = top3Q[off + 2];
                  }
                }
                const oldQ = fullQuality[ci];
                if (newQ !== oldQ) {
                  const w = weights[ci];
                  baseHistogram[oldQ] -= w;
                  baseHistogram[newQ] += w;
                  baseQuality[ci] = newQ;
                  baseDirty[baseDirtyLen++] = ci;
                }
              }
              for (let oi = ownedOffsets[bi], oend = ownedOffsets[bi + 1]; oi < oend; oi += 1) {
                const ci = ownedCases[oi];
                const off = ci * 3;
                const id1 = top3Id[off + 1];
                let newQ = 0;
                if (id1 !== -1) {
                  if (id1 !== a && id1 !== b) newQ = top3Q[off + 1];
                  else {
                    const id2 = top3Id[off + 2];
                    if (id2 !== -1 && id2 !== a && id2 !== b) newQ = top3Q[off + 2];
                  }
                }
                const oldQ = fullQuality[ci];
                if (newQ !== oldQ) {
                  const w = weights[ci];
                  baseHistogram[oldQ] -= w;
                  baseHistogram[newQ] += w;
                  baseQuality[ci] = newQ;
                  baseDirty[baseDirtyLen++] = ci;
                }
              }
              baseReady = true;
            }

            if (!xReady) {
              xHistogram.set(baseHistogram);
              xDirtyLen = 0;
              for (let p = candOffsets[x], end = candOffsets[x + 1]; p < end; p += 1) {
                const ci = candCases[p];
                const q = candRanks[p];
                const old = baseQuality[ci];
                if (q > old) {
                  const w = weights[ci];
                  xHistogram[old] -= w;
                  xHistogram[q] += w;
                  xDirtyCi[xDirtyLen] = ci;
                  xDirtyPrev[xDirtyLen] = old;
                  xDirtyLen += 1;
                  baseQuality[ci] = q;
                }
              }
              xReady = true;
            }

            histogram.set(xHistogram);
            for (let p = candOffsets[y], end = candOffsets[y + 1]; p < end; p += 1) {
              const ci = candCases[p];
              const q = candRanks[p];
              const old = baseQuality[ci];
              if (q > old) {
                const w = weights[ci];
                histogram[old] -= w;
                histogram[q] += w;
              }
            }

            const cmp = compareHistograms(histogram, passHistogram, rankCount);
            if (cmp < 0) continue;
            if (!base) {
              base = new Array(K - 2);
              let bw = 0;
              for (let idx = 0; idx < K; idx += 1) {
                if (idx !== ai && idx !== bi) base[bw++] = selected[idx];
              }
            }
            const lo = x < y ? x : y;
            const hi = x < y ? y : x;
            if (cmp > 0 || (cmp === 0 && mergedIdsLess(base, lo, hi, passSelected))) {
              bestMove = true;
              passHistogram = histogram.slice();
              passSelected = [...base, lo, hi].sort((l, r) => l - r);
            }
          }

          if (xReady) {
            for (let i = 0; i < xDirtyLen; i += 1) baseQuality[xDirtyCi[i]] = xDirtyPrev[i];
          }
        }

        if (baseReady) {
          for (let i = 0; i < baseDirtyLen; i += 1) {
            const ci = baseDirty[i];
            baseQuality[ci] = fullQuality[ci];
          }
        }
      }
    }

    if (!bestMove) break;
    selected = passSelected;
    bestHistogram = passHistogram;
  }

  return { selected, qualityVector: histogramVector(bestHistogram, qualityValues), passes };
}
