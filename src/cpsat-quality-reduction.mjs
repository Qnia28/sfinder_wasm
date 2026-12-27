import { reduceQualityCandidates } from './cover-quality-reduction.mjs';

// Only for proven minimum covers with interchangeable quality ties.
export async function reduceMinimumCover(classes, matrix, candidateCount, selected, api, remainingMs, onProgress, solve, resume) {
  let active = Array.from({ length: candidateCount }, (_, i) => i);
  let forced;
  if (matrix.reduced) {
    forced = new Set(classes.filter(c => c.row.length === 1).map(c => c.row[0][0]));
    active = active.filter(id => !forced.has(id));
  } else {
    const original = new Set(selected), possible = new Set(active);
    ruleOutFixed(possible, classes, original, original);
    if (!possible.size) return { active, forced: new Set(), selected };
    ({ active, forced, selected } = reduceQualityCandidates(matrix, candidateCount, selected));
  }
  const seed = new Set(selected), kept = new Set(active);
  for (const entry of classes) fold(entry, forced, kept);
  // The deterministic JS folds can be rebuilt from the original seed. Only
  // proveFixed spends CP time. A pending set is not a proof of fixed literals.
  const coverage = resume && resume.remaining === undefined ? resume
    : await proveFixed(classes, active, seed, forced.size, api, remainingMs, onProgress, solve, resume);
  if (coverage.remaining !== undefined) return { coverage };
  const { fixed } = coverage;
  if (fixed.size) {
    for (const id of fixed) {
      if (seed.has(id)) forced.add(id);
      kept.delete(id);
    }
    active = [...kept];
    for (const entry of classes) fold(entry, forced, kept);
  }
  return { active, forced, selected, coverage };
}

function fold(entry, forced, kept) {
  let best = entry.baseline ?? 0;
  for (const [id, q] of entry.row) if (forced.has(id)) best = Math.max(best, q);
  entry.baseline = best;
  entry.row = entry.row.filter(([id, q]) => q > best && kept.has(id));
}

// A witness and all its one-for-one swaps refute many fixed literals at once.
// A replacement need only cover the rows uniquely covered by the outgoing ID.
function ruleOutFixed(fixed, classes, seed, chosen) {
  for (const id of fixed) if (seed.has(id) !== chosen.has(id)) fixed.delete(id);
  const swaps = new Map();
  for (const { row, baseline } of classes) {
    if (baseline) continue;
    let owner;
    for (const [id] of row) if (chosen.has(id)) {
      if (owner !== undefined) { owner = undefined; break; }
      owner = id;
    }
    if (owner === undefined) continue;
    const previous = swaps.get(owner);
    if (!previous) swaps.set(owner, row.map(([id]) => id));
    else if (previous.length > 1) swaps.set(owner, previous.filter(i => row.some(([id]) => id === i)));
  }
  for (const ids of swaps.values()) if (ids.length > 1) for (const id of ids) fixed.delete(id);
}

async function proveFixed(classes, active, seed, forcedCount, api, remainingMs, onProgress, solve, resume) {
  const fixed = new Set(resume?.fixed ?? active);
  if (!resume) ruleOutFixed(fixed, classes, seed, seed);
  if (!fixed.size) return { fixed };
  const { CpModel, CpSolver, LinearExpr } = api;
  const model = new CpModel(), cp = new CpSolver();
  const x = new Map(active.map(id => [id, model.newBoolVar('x' + id)]));
  const seen = new Set();
  for (const { row, baseline } of classes) {
    if (baseline) continue;
    const ids = row.map(([id]) => id), key = ids.join(',');
    if (seen.has(key)) continue;
    seen.add(key);
    model.addBoolOr(ids.map(id => x.get(id)));
  }
  model.add(LinearExpr.sum([...x.values()]).eq(seed.size - forcedCount));

  let budget = resume?.remaining ?? 10;
  while (fixed.size) {
    // Maximize differences from the seed on the IDs still under consideration.
    // Omitting the constant leaves the seed's objective at -selectedFixed.
    const ids = [...fixed];
    model.maximize(LinearExpr.weightedSum(ids.map(i => x.get(i)), ids.map(i => seed.has(i) ? -1 : 1)));
    const remaining = remainingMs();
    if (remaining !== null && remaining <= 0) return { fixed: new Set() };
    const { status, time } = await solve(cp, model, {
      numWorkers: 1, subsolvers: ['max_lp'], randomSeed: 1, relativeGapLimit: 0, absoluteGapLimit: 0,
      maxDeterministicTime: budget,
      ...(remaining === null ? {} : { maxTimeInSeconds: remaining / 1000 }),
      executor: 'direct',
    });
    budget -= time;
    onProgress?.({ kind: 'attempt-return', phase: 'coverage', status });
    // Exhausting the reduction's own budget discards all unproven candidates, even on PAUSED.
    if (budget <= 0) return { fixed: new Set() };
    if (status === 'PAUSED') return { fixed, remaining: budget };
    if (status !== 'OPTIMAL') return { fixed: new Set() };
    if (cp.bestObjectiveBound() === -ids.filter(i => seed.has(i)).length) return { fixed };
    ruleOutFixed(fixed, classes, seed, new Set(active.filter(i => cp.value(x.get(i)))));
  }
  return { fixed };
}
