import { computeQualityVectorCsr, createNumericCoverageFromCsr, makeOrderCountQuality } from './cover-matrix.mjs';

// At minimum K no candidate can be spent solely on rows already covered.
// Replacement is allowed only when quality ties are interchangeable.
export function reduceQualityCandidates({ offsets, ids, qualities }, candidateCount, selected) {
  const seed = new Set(selected), forced = new Set();
  const baseline = new Uint32Array(offsets.length - 1);
  const active = new Uint8Array(candidateCount).fill(1);
  const needed = new Uint8Array(candidateCount);
  for (;;) {
    for (let r = 0; r < baseline.length; r++) {
      if (baseline[r]) continue;
      let only = -1;
      for (let e = offsets[r]; e < offsets[r + 1]; e++) {
        if (!active[ids[e]]) continue;
        if (only !== -1 && only !== ids[e]) { only = -1; break; }
        only = ids[e];
      }
      if (only !== -1) forced.add(only);
    }
    needed.fill(0);
    for (let r = 0; r < baseline.length; r++) {
      for (let e = offsets[r]; e < offsets[r + 1]; e++) {
        if (forced.has(ids[e])) baseline[r] = Math.max(baseline[r], qualities[e]);
      }
      if (!baseline[r]) for (let e = offsets[r]; e < offsets[r + 1]; e++) needed[ids[e]] = 1;
    }
    for (let i = 0; i < candidateCount; i++) active[i] &= needed[i];
    if (!removeDominated(offsets, ids, qualities, baseline, active, seed)) break;
  }
  return { active: [...active.keys()].filter(i => active[i]), forced, baseline, selected: [...seed].sort((a, b) => a - b) };
}

function removeDominated(offsets, ids, qualities, baseline, active, seed) {
  const starts = new Uint32Array(active.length + 1);
  const shortest = new Uint32Array(active.length);
  const length = new Uint32Array(active.length).fill(0xffffffff);
  for (let r = 0; r < baseline.length; r++) {
    const width = offsets[r + 1] - offsets[r];
    for (let e = offsets[r]; e < offsets[r + 1]; e++) {
      const id = ids[e];
      if (!active[id] || qualities[e] <= baseline[r]) continue;
      starts[id + 1]++;
      if (width < length[id]) { length[id] = width; shortest[id] = r; }
    }
  }
  for (let i = 1; i < starts.length; i++) starts[i] += starts[i - 1];
  if (!starts.at(-1)) return false;
  const rows = new Uint32Array(starts.at(-1)), values = new Uint32Array(rows.length);
  const next = starts.slice();
  for (let r = 0; r < baseline.length; r++) {
    for (let e = offsets[r]; e < offsets[r + 1]; e++) {
      const id = ids[e];
      if (!active[id] || qualities[e] <= baseline[r]) continue;
      const slot = next[id]++;
      rows[slot] = r;
      values[slot] = qualities[e];
    }
  }
  let changed = false;
  // Visit higher IDs first so the lowest ID survives among identical columns.
  for (let id = active.length - 1; id >= 0; id--) {
    if (!active[id]) continue;
    const r = shortest[id], count = starts[id + 1] - starts[id];
    // A replacement must occur even in the shortest row containing id.
    for (let e = offsets[r]; e < offsets[r + 1]; e++) {
      const other = ids[e];
      if (id === other || !active[other] || starts[other + 1] - starts[other] < count) continue;
      if (!dominates(other, id)) continue;
      if (seed.delete(id)) seed.add(other);
      active[id] = 0;
      changed = true;
      break;
    }
  }
  return changed;

  function dominates(other, id) {
    for (let i = starts[id]; i < starts[id + 1]; i++) {
      const r = rows[i], end = offsets[r + 1];
      let e = offsets[r];
      while (e < end && (ids[e] !== other || qualities[e] < values[i])) e++;
      if (e === end) return false;
    }
    return true;
  }
}

export function compactQualityCover(matrix, keys, selected) {
  const { active, forced, baseline, selected: hint } = reduceQualityCandidates(matrix, keys.length, selected);
  if (active.length === keys.length) return null;
  const local = new Int32Array(keys.length).fill(-1);
  const reducedKeys = active.map((id, i) => { local[id] = i; return keys[id]; });
  const fixedKeys = [...forced].map(id => keys[id]);
  const offsets = new Uint32Array(baseline.length + 2);
  const ids = new Uint32Array(matrix.ids.length + 1), qualities = new Uint32Array(ids.length);
  let rows = 0, entries = 0, anchor = 0;
  for (let r = 0; r < baseline.length; r++) {
    for (let e = matrix.offsets[r]; e < matrix.offsets[r + 1]; e++) {
      const id = local[matrix.ids[e]], q = matrix.qualities[e];
      if (id < 0 || q <= baseline[r]) continue;
      ids[entries] = id;
      qualities[entries++] = q;
    }
    if (entries === offsets[rows]) continue;
    if (baseline[r]) {
      ids[entries] = active.length;
      qualities[entries++] = anchor = baseline[r];
    }
    offsets[++rows] = entries;
  }
  // A single mandatory representative carries the best fixed quality of
  // each remaining row. Its extra singleton contributes the same to every cover.
  if (anchor) {
    reducedKeys.push(fixedKeys.pop());
    ids[entries] = active.length;
    qualities[entries++] = anchor;
    offsets[++rows] = entries;
  }
  const reduced = createNumericCoverageFromCsr({ keys: reducedKeys, orderedCaseIds: [...Array(rows).keys()],
    offsets: offsets.slice(0, rows + 1), ids: ids.slice(0, entries), qualities: qualities.slice(0, entries) });
  const sizeKeys = hint.filter(id => local[id] >= 0).map(id => keys[id]);
  if (anchor) sizeKeys.push(reducedKeys.at(-1));
  const index = new Map(keys.map((key, id) => [key, id]));
  function restore(result) {
    const chosen = [...result.keys, ...fixedKeys].map(key => index.get(key)).sort((a, b) => a - b);
    const ids = new Set(chosen);
    const qualityVector = computeQualityVectorCsr(matrix, ids);
    if (ids.size !== selected.length || !qualityVector) throw new Error('invalid reduced quality witness');
    return { ...result, keys: chosen.map(id => keys[id]), count: chosen.length, qualityVector };
  }
  return { coverage: reduced.coverage, qualityFor: makeOrderCountQuality(reduced.qualityIndex), sizeKeys, restore };
}
