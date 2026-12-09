// Fixed-size optimal quality model.
// Original row multiplicities are weights. Stable-ID proof, when requested, follows quality.
import { computeQualityVectorCsr } from './cover-matrix.mjs';

const check = (condition, message) => { if (!condition) throw new Error(message); };
const QUALITY_ATTEMPTS = [
  { repairHint: true, randomSeed: 1, capMultiplier: 1 },
  { repairHint: true, randomSeed: 2, capMultiplier: 1 },
  { repairHint: false, randomSeed: 2, capMultiplier: 1 },
  { repairHint: false, randomSeed: 1, capMultiplier: 2 },
  { repairHint: true, randomSeed: 3, capMultiplier: 4 },
  { repairHint: false, randomSeed: 3, capMultiplier: 8 },
  { repairHint: true, randomSeed: 4 },
];
const TIE_ATTEMPTS = [{ repairHint: false, randomSeed: 1 }];
const WIDEN_OBJECTIVE_CAP = 1e12;

function rowsToCsr(rows) {
  const offsets = [0], ids = [], qualities = [];
  for (const row of rows) {
    for (const [id, q] of row) { ids.push(id); qualities.push(q); }
    offsets.push(ids.length);
  }
  return { offsets, ids, qualities };
}

function qualityCounts(vector, levels) {
  const counts = new Array(levels.length);
  let below = vector.length;
  for (let i = levels.length - 1; i >= 0; i--) {
    while (below > 0 && vector[below - 1] >= levels[i]) below--;
    counts[i] = vector.length - below;
  }
  return counts;
}

const qualityObjective = (counts, weights) => counts.reduce((sum, n, i) => sum + n * weights[i], 0);

// `onProgress` reports JS-side stage boundaries only: `cp.solve` keeps its plain
// options, because an OR-Tools event callback changes the native entry point.
export async function solveCpsatQualityModel({ keys, rows, count, seed, matrix = rowsToCsr(rows) }, api,
  { limitMs = null, anyTie = false, onProgress = null } = {}) {
  const { CpModel, CpSolver, LinearExpr } = api;
  const memoryTrace = globalThis.__secondaryMemoryTrace;
  const started = performance.now();
  memoryTrace?.('model-begin');
  const model = new CpModel(), cp = new CpSolver();
  const x = keys.map((_, i) => model.newBoolVar('x' + i));
  check(Number.isSafeInteger(count) && count >= 0 && count <= keys.length, 'invalid CP-SAT cover size');
  check(limitMs === null || Number.isFinite(limitMs) && limitMs > 0, 'invalid CP time limit');
  let selected = [...seed].sort((a, b) => a - b);
  const validate = () => {
    check(selected.length === count && new Set(selected).size === count && selected.every(i => Number.isInteger(i) && i >= 0 && i < keys.length), 'invalid CP-SAT witness size');
    const vector = computeQualityVectorCsr(matrix, new Set(selected));
    check(vector !== null, 'CP witness misses an original row');
    return vector;
  };
  let qualityVector = validate();
  model.add(LinearExpr.sum(x).eq(count));
  memoryTrace?.('normalize-begin');
  const unique = new Map();
  for (const row of rows) {
    const normalized = new Map();
    for (const [id, q] of row) {
      check(Number.isInteger(id) && id >= 0 && id < keys.length && Number.isSafeInteger(q) && q > 0 && q <= 0xffffffff, 'invalid CP quality edge');
      normalized.set(id, Math.max(q, normalized.get(id) ?? 0));
    }
    const entries = [...normalized].sort((a, b) => a[0] - b[0]), key = JSON.stringify(entries);
    const previous = unique.get(key);
    if (previous) previous.weight++; else unique.set(key, { row: entries, weight: 1 });
  }
  const classes = [...unique.values()], ors = new Map(), coverageRows = new Set();
  memoryTrace?.('normalize-end', { classes:classes.length });
  const logicalOr = ids => {
    if (!ids.length) return 0;
    if (ids.length === 1) return x[ids[0]];
    const key = ids.join(','); let variable = ors.get(key);
    if (!variable) {
      variable = model.newBoolVar('y' + ors.size);
      // R17 minimal candidate: restore the DEV encoding for exact quality ORs.
      // Boolean-equivalent encodings have different CP search behaviour.
      model.addMaxEquality(variable, ids.map(id => x[id]));
      ors.set(key, variable);
    }
    return variable;
  };
  for (const { row } of classes) {
    const ids = row.map(([id]) => id), key = ids.join(',');
    if (!coverageRows.has(key)) { coverageRows.add(key); model.addBoolOr(ids.map(id => x[id])); }
  }
  const levels = [...new Set(rows.flatMap(row => row.map(([, q]) => q)))].sort((a, b) => a - b);
  if (levels.length > 1) levels.shift();
  memoryTrace?.('coverage-levels-ready', { levels:levels.length, coverageRows:coverageRows.size });
  onProgress?.({ kind: 'model-ready', levels: levels.length, coverageRows: coverageRows.size });
  const describeLevel = level => {
    const groups = new Map();
    let reachable = 0;
    for (const { row, weight } of classes) {
      const ids = row.filter(([, q]) => q >= level).map(([id]) => id);
      if (!ids.length) continue;
      reachable += weight;
      const key = ids.join(','), previous = groups.get(key);
      if (previous) previous.weight += weight; else groups.set(key, { ids, weight });
    }
    return { level, entries: [...groups.values()], reachable };
  };
  const materializeTerm = ({ entries }) =>
    LinearExpr.weightedSum(entries.map(g => logicalOr(g.ids)), entries.map(g => g.weight));
  const radix = rows.length + 1;
  let baseBatch = 3, status = 'UNKNOWN';
  while (radix ** baseBatch > 2 ** 45 && baseBatch > 1) baseBatch--;
  const stages = [];
  let previousCount = rows.length;
  let retryCount = 0, retriedStages = 0, maxStageDeterministicTime = 0;
  const remainingMs = () => limitMs === null ? null : limitMs - (performance.now() - started);

  async function optimize(expression, phase, detail, terms, weights) {
    const quality = phase === 'quality';
    const { variables, constraints } = model.proto();
    const stage = { phase, ...detail, stageIndex: stages.length };
    const variableCount = variables?.length ?? 0, constraintCount = constraints?.length ?? 0;
    memoryTrace?.('stage-model-ready', { ...stage, variables: variableCount, constraints: constraintCount });
    onProgress?.({ kind: 'stage-start', phase, stageIndex: stage.stageIndex });
    const stageCap = Math.min(150, Math.max(60, 0.01 * (variableCount + constraintCount)));
    const attempts = quality ? QUALITY_ATTEMPTS : TIE_ATTEMPTS;
    let hintNeedsUpdate = true, bestHintObjective;
    model.maximize(expression);
    for (const [attempt, { repairHint, randomSeed, capMultiplier }] of attempts.entries()) {
      let remaining = remainingMs();
      if (remaining !== null && remaining <= 0) { status = 'TIMEOUT'; return false; }
      if (hintNeedsUpdate) {
        model.proto().solutionHint = undefined;
        const chosen = new Set(selected);
        for (let i = 0; i < x.length; i++) model.addHint(x[i], chosen.has(i) ? 1 : 0);
        hintNeedsUpdate = false;
        remaining = remainingMs();
        if (remaining !== null && remaining <= 0) { status = 'TIMEOUT'; return false; }
      }
      if (attempt > 0) retryCount++;
      if (attempt === 1) retriedStages++;
      status = cp.statusName(await cp.solve(model, {
        numWorkers: 1, subsolvers: ['max_lp'], repairHint, randomSeed,
        addZeroHalfCuts: false, useSatInprocessing: false, relativeGapLimit: 0, absoluteGapLimit: 0,
        ...(capMultiplier === undefined ? {} : { maxDeterministicTime: capMultiplier * stageCap }),
        ...(remaining === null ? {} : { maxTimeInSeconds: remaining / 1000 }),
        executor: 'direct',
      }));
      const deterministicTime = cp.response?.()?.deterministicTime ?? 0;
      maxStageDeterministicTime = Math.max(maxStageDeterministicTime, deterministicTime);
      memoryTrace?.('stage-solve-return', { ...stage, attempt, status, deterministicTime });
      onProgress?.({ kind: 'attempt-return', phase, stageIndex: stage.stageIndex, attempt, status, deterministicTime });

      if (status === 'UNKNOWN') continue;
      if (status !== 'OPTIMAL' && status !== 'FEASIBLE') return false;
      if (quality && status === 'FEASIBLE') {
        bestHintObjective ??= qualityObjective(qualityCounts(qualityVector, detail.levels), weights);
        // Compare the integer expression, rather than the solver's floating-point objective.
        const objective = cp.value(expression);
        if (objective <= bestHintObjective) continue;
        bestHintObjective = objective;
      }
      selected = x.flatMap((variable, id) => cp.value(variable) ? [id] : []);
      qualityVector = validate();
      if (status === 'OPTIMAL') break;
      hintNeedsUpdate = true;
    }
    if (status !== 'OPTIMAL') {
      if (limitMs !== null && remainingMs() <= 0) status = 'TIMEOUT';
      return false;
    }
    const counts = quality ? qualityCounts(qualityVector, detail.levels) : null;
    const exact = quality
      ? qualityObjective(counts, weights)
      : selected.filter(id => id >= detail.start && id < detail.start + detail.length).reduce((value, id) => value + 2 ** (detail.start + detail.length - 1 - id), 0);
    const tolerance = Math.max(1e-6, Math.abs(exact) * Number.EPSILON * 16);
    check(Number.isSafeInteger(exact) && tolerance < 0.25 && Math.abs(cp.objectiveValue() - exact) <= tolerance && Math.abs(cp.bestObjectiveBound() - exact) <= tolerance, 'CP objective/bound does not prove exact integer target');
    if (quality) {
      terms.forEach((expr, i) => model.add(expr.eq(counts[i])));
      previousCount = counts.at(-1);
    } else model.add(expression.eq(exact));
    stages.push({ phase, ...detail, exactObjective: exact });
    onProgress?.({ kind: 'stage-complete', phase, stageIndex: stage.stageIndex });
    return true;
  }
  let qualityComplete = true, pending;
  const radixFor = meta => Math.min(previousCount, meta.reachable) + 1;
  for (let start = 0; start < levels.length;) {
    const metas = [pending ?? describeLevel(levels[start])];
    pending = undefined;
    for (let i = start + 1; i < Math.min(start + baseBatch, levels.length); i++) metas.push(describeLevel(levels[i]));
    const radices = metas.map(radixFor);
    let product = radices.reduce((a, b) => a * b, 1);
    while (start + metas.length < levels.length) {
      const next = describeLevel(levels[start + metas.length]), r = radixFor(next);
      if (r > Math.floor(WIDEN_OBJECTIVE_CAP / product)) { pending = next; break; }
      metas.push(next);
      radices.push(r);
      product *= r;
    }
    const block = metas.map(meta => meta.level);
    memoryTrace?.('quality-batch-begin', { start,levels:block });
    const terms = metas.map(materializeTerm);
    const weights = new Array(block.length);
    let weight = 1;
    for (let i = block.length - 1; i >= 0; i--) { weights[i] = weight; weight *= radices[i]; }
    const expression = LinearExpr.weightedSum(terms, weights);
    if (!await optimize(expression, 'quality', { levels: block }, terms, weights)) { qualityComplete = false; break; }
    start += block.length;
  }
  let tieComplete = qualityComplete && !anyTie;
  if (tieComplete) for (let start = 0; start < keys.length; start += 30) {
    const block = x.slice(start, start + 30);
    if (!await optimize(LinearExpr.weightedSum(block, block.map((_, i) => 2 ** (block.length - 1 - i))), 'tie', { start, length: block.length })) { tieComplete = false; break; }
  }
  return { count, keys: selected.map(i => keys[i]), qualityVector,
    completed: qualityComplete && (anyTie || tieComplete), qualityComplete, tieComplete, status, searchedStates: 0, stages,
    retryCount, retriedStages, maxStageDeterministicTime };
}
