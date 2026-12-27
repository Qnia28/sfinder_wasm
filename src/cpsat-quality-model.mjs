// Fixed-size optimal quality model.
// Original row multiplicities are weights. Stable-ID proof, when requested, follows quality.
import { computeQualityVectorCsr } from './cover-matrix.mjs';
import { reduceMinimumCover } from './cpsat-quality-reduction.mjs';

const check = (condition, message) => { if (!condition) throw new Error(message); };
const QUALITY_ATTEMPTS = [
  { repairHint: false, randomSeed: 1, capMultiplier: 1 },
  { repairHint: true, randomSeed: 2, capMultiplier: 1 },
  { repairHint: false, randomSeed: 2, capMultiplier: 1 },
  { repairHint: true, randomSeed: 1, capMultiplier: 2 },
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

function variableCounts(vector, levels, constants) {
  const counts = new Array(levels.length);
  let below = vector.length;
  for (let i = levels.length - 1; i >= 0; i--) {
    while (below > 0 && vector[below - 1] >= levels[i]) below--;
    counts[i] = vector.length - below - constants[i];
  }
  return counts;
}

const qualityObjective = (counts, weights) => counts.reduce((sum, n, i) => sum + n * weights[i], 0);

// `onProgress` reports JS-side reduction events only: `cp.solve` keeps its plain
// options, because an OR-Tools event callback changes the native entry point.
export async function solveCpsatQualityModel({ keys, rows, count, seed, matrix = rowsToCsr(rows), minimumProven = false }, api,
  { limitMs = null, anyTie = false, onProgress = null, deterministicLimit = Infinity, resume = null } = {}) {
  const { CpModel, CpSolver, LinearExpr } = api;
  const started = performance.now();
  const model = new CpModel(), cp = new CpSolver();
  const remainingMs = () => limitMs === null ? null : limitMs - (performance.now() - started);
  let spent = 0;
  async function solve(solver, problem, params) {
    const left = deterministicLimit - spent;
    if (left <= 0) return { status: 'PAUSED', time: 0 };
    const capped = left < (params.maxDeterministicTime ?? Infinity);
    // OR-Tools 9.15 hint repair can abort if the step-2 cap expires while loading its local model.
    if (Number.isFinite(deterministicLimit)) params.repairHint = false;
    if (capped) params.maxDeterministicTime = left;
    const status = solver.statusName(await solver.solve(problem, params));
    const time = solver.response?.()?.deterministicTime ?? 0;
    spent += time;
    // CP can stop just short of its cap. Do not retry or promote a partial hint.
    if (capped && (status === 'UNKNOWN' || status === 'FEASIBLE')) {
      return { status: limitMs !== null && remainingMs() <= 0 ? 'TIMEOUT' : 'PAUSED', time };
    }
    return { status, time };
  }
  check(Number.isSafeInteger(count) && count >= 0 && count <= keys.length, 'invalid CP-SAT cover size');
  let selected = [...seed].sort((a, b) => a - b);
  const validate = () => {
    check(selected.length === count && new Set(selected).size === count && selected.every(i => Number.isInteger(i) && i >= 0 && i < keys.length), 'invalid CP-SAT witness size');
    const vector = computeQualityVectorCsr(matrix, new Set(selected));
    check(vector !== null, 'CP witness misses an original row');
    return vector;
  };
  let qualityVector = validate();
  const { offsets, ids, qualities } = matrix;
  const rowCount = offsets.length - 1;
  const unique = new Map(), levelsSeen = new Set();
  for (let r = 0; r < rowCount; r++) {
    const normalized = new Map();
    for (let i = offsets[r]; i < offsets[r + 1]; i++) {
      const id = ids[i], q = qualities[i];
      check(Number.isInteger(id) && id >= 0 && id < keys.length && Number.isSafeInteger(q) && q > 0 && q <= 0xffffffff, 'invalid CP quality edge');
      levelsSeen.add(q);
      normalized.set(id, Math.max(q, normalized.get(id) ?? 0));
    }
    const entries = [...normalized].sort((a, b) => a[0] - b[0]), key = JSON.stringify(entries);
    const previous = unique.get(key);
    if (previous) previous.weight++; else unique.set(key, { row: entries, weight: 1 });
  }
  const classes = [...unique.values()], ors = new Map(), coverageRows = new Set();
  const reduction = minimumProven && anyTie
    ? await reduceMinimumCover(classes, matrix, keys.length, selected, api, remainingMs, onProgress, solve, resume?.coverage)
    : { active: [...keys.keys()], forced: new Set(), selected };
  const { active, forced, coverage } = reduction;
  if (coverage?.remaining !== undefined) return paused({ coverage });
  const hint = resume?.selected ?? reduction.selected;
  if (hint !== selected) {
    selected = hint;
    qualityVector = validate();
  }
  if (!active.length && forced.size === count && anyTie) {
    return { count, keys: selected.map(i => keys[i]), qualityVector, completed: true, qualityComplete: true,
      tieComplete: false, status: 'OPTIMAL', searchedStates: 0, stages: [], retryCount: 0, retriedStages: 0, maxStageDeterministicTime: 0,
      deterministicTime: spent };
  }
  const x = new Array(keys.length);
  for (const i of active) x[i] = model.newBoolVar('x' + i);
  model.add(LinearExpr.sum(active.map(i => x[i])).eq(count - forced.size));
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
  for (const { row, baseline } of classes) {
    if (baseline) continue;
    const ids = row.map(([id]) => id), key = ids.join(',');
    if (!coverageRows.has(key)) { coverageRows.add(key); model.addBoolOr(ids.map(id => x[id])); }
  }
  const levels = [...levelsSeen].sort((a, b) => a - b);
  if (levels.length > 1) levels.shift();
  onProgress?.({ kind: 'model-ready', levels: levels.length, coverageRows: coverageRows.size });
  const describeLevel = level => {
    const groups = new Map();
    let reachable = 0, constant = 0;
    for (const { row, weight, baseline } of classes) {
      if (baseline >= level) { constant += weight; continue; }
      const ids = row.filter(([, q]) => q >= level).map(([id]) => id);
      if (!ids.length) continue;
      reachable += weight;
      const key = ids.join(','), previous = groups.get(key);
      if (previous) previous.weight += weight; else groups.set(key, { ids, weight });
    }
    return { level, entries: [...groups.values()], reachable, constant };
  };
  const materializeTerm = ({ entries }) =>
    LinearExpr.weightedSum(entries.map(g => logicalOr(g.ids)), entries.map(g => g.weight));
  const radix = rowCount + 1;
  let baseBatch = 3, status = 'OPTIMAL';
  while (radix ** baseBatch > 2 ** 45 && baseBatch > 1) baseBatch--;
  const stages = [];
  let previousCount = rowCount;
  let retryCount = 0, retriedStages = 0, maxStageDeterministicTime = 0;

  async function optimize(expression, phase, detail, terms, weights, constants) {
    const quality = phase === 'quality';
    const { variables, constraints } = model.proto();
    const variableCount = variables?.length ?? 0, constraintCount = constraints?.length ?? 0;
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
        for (const i of active) model.addHint(x[i], chosen.has(i) ? 1 : 0);
        hintNeedsUpdate = false;
        remaining = remainingMs();
        if (remaining !== null && remaining <= 0) { status = 'TIMEOUT'; return false; }
      }
      if (attempt > 0) retryCount++;
      if (attempt === 1) retriedStages++;
      const attemptResult = await solve(cp, model, {
        numWorkers: 1, subsolvers: ['max_lp'], repairHint, randomSeed,
        addZeroHalfCuts: false, useSatInprocessing: false, relativeGapLimit: 0, absoluteGapLimit: 0,
        ...(capMultiplier === undefined ? {} : { maxDeterministicTime: capMultiplier * stageCap }),
        ...(remaining === null ? {} : { maxTimeInSeconds: remaining / 1000 }),
        executor: 'direct',
      });
      status = attemptResult.status;
      maxStageDeterministicTime = Math.max(maxStageDeterministicTime, attemptResult.time);

      if (status === 'UNKNOWN') continue;
      if (status !== 'OPTIMAL' && status !== 'FEASIBLE') return false;
      if (quality && status === 'FEASIBLE') {
        bestHintObjective ??= qualityObjective(variableCounts(qualityVector, detail.levels, constants), weights);
        // Compare the integer expression, rather than the solver's floating-point objective.
        const objective = cp.value(expression);
        if (objective <= bestHintObjective) continue;
        bestHintObjective = objective;
      }
      selected = [...forced, ...active.filter(i => cp.value(x[i]))].sort((a, b) => a - b);
      qualityVector = validate();
      if (status === 'OPTIMAL') break;
      hintNeedsUpdate = true;
    }
    if (status !== 'OPTIMAL') {
      if (limitMs !== null && remainingMs() <= 0) status = 'TIMEOUT';
      return false;
    }
    const counts = quality ? variableCounts(qualityVector, detail.levels, constants) : null;
    const exact = quality
      ? qualityObjective(counts, weights)
      : selected.filter(id => id >= detail.start && id < detail.start + detail.length).reduce((value, id) => value + 2 ** (detail.start + detail.length - 1 - id), 0);
    const tolerance = Math.max(1e-6, Math.abs(exact) * Number.EPSILON * 16);
    check(Number.isSafeInteger(exact) && tolerance < 0.25 && Math.abs(cp.objectiveValue() - exact) <= tolerance && Math.abs(cp.bestObjectiveBound() - exact) <= tolerance, 'CP objective/bound does not prove exact integer target');
    if (quality) {
      lockCounts(terms, counts, constants);
    } else model.add(expression.eq(exact));
    stages.push({ phase, ...detail, exactObjective: exact });
    return true;
  }
  function lockCounts(terms, counts, constants) {
    terms.forEach((expr, i) => model.add(expr.eq(counts[i])));
    previousCount = counts.at(-1) + constants.at(-1);
  }
  function paused(record) {
    return { completed: false, status: 'PAUSED', resume: record, deterministicTime: spent };
  }
  let qualityComplete = true, pending, index = 0;
  while (pending || index < levels.length) {
    const metas = [], radices = [];
    let product = 1;
    while (pending || index < levels.length) {
      const meta = pending ?? describeLevel(levels[index++]);
      pending = undefined;
      if (!meta.reachable) continue;
      // The previous total bounds both the forced and variable contributions.
      const r = Math.min(previousCount - meta.constant, meta.reachable) + 1;
      if (metas.length >= baseBatch && r > Math.floor(WIDEN_OBJECTIVE_CAP / product)) {
        pending = meta;
        break;
      }
      metas.push(meta);
      radices.push(r);
      product *= r;
    }
    if (!metas.length) break;
    const block = metas.map(meta => meta.level);
    const constants = metas.map(meta => meta.constant);
    const terms = metas.map(materializeTerm);
    const weights = new Array(block.length);
    let weight = 1;
    for (let i = block.length - 1; i >= 0; i--) { weights[i] = weight; weight *= radices[i]; }
    const expression = LinearExpr.weightedSum(terms, weights);
    if (stages.length < (resume?.finished ?? 0)) {
      // Later stages preserve every exact count, so the last proven witness
      // reconstructs all earlier equalities and the same mixed-radix boundaries.
      const counts = variableCounts(qualityVector, block, constants);
      lockCounts(terms, counts, constants);
      stages.push({ phase: 'quality', levels: block, exactObjective: qualityObjective(counts, weights) });
    } else if (!await optimize(expression, 'quality', { levels: block }, terms, weights, constants)) {
      if (status === 'PAUSED') return paused({ coverage, finished: stages.length, selected });
      qualityComplete = false;
      break;
    }
  }
  let tieComplete = qualityComplete && !anyTie;
  if (tieComplete) for (let start = 0; start < keys.length; start += 30) {
    const block = x.slice(start, start + 30);
    if (!await optimize(LinearExpr.weightedSum(block, block.map((_, i) => 2 ** (block.length - 1 - i))), 'tie', { start, length: block.length })) { tieComplete = false; break; }
  }
  return { count, keys: selected.map(i => keys[i]), qualityVector,
    completed: qualityComplete && (anyTie || tieComplete), qualityComplete, tieComplete, status, searchedStates: 0, stages,
    retryCount, retriedStages, maxStageDeterministicTime, deterministicTime: spent };
}
