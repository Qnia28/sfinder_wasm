import { numericPacked } from './cover-matrix.mjs';

export const DEFAULT_OPTIMAL_PROBE_TUNING = Object.freeze({
  probeSlotCutoff: 14, probeHardSlotCutoff: 9, probeFullBudget: 100000, probeSeedBudget: 1000,
});
export const DEFAULT_BOUNDED_QUALITY_TUNING = Object.freeze({
  candidateCutoff: 192, slotCutoff: 16, highBudget: 100000, lowBudget: 10000,
  dominanceBudget: 2500, thresholdBudget: 5000,
});
export const DOMINANCE_STAGE_LIMITS = Object.freeze({
  maxKernelEntries: 512, maxCandidates: 256, maxMatrixCells: 1500000,
});
const wide = Object.freeze({ minCases: 200, minSolutions: 112, minEntries: 2200 });
const large = Object.freeze({ minCases: 650, minSolutions: 105, minEntries: 6000 });
export const SIZE_SOLVER_THRESHOLDS = Object.freeze({ cpsatMinKernel: wide, hardKernelRules: Object.freeze([wide, large]) });

const budget = [0, 0xfffffffd], cutoff = [0, 0x7fffffff], depth = [-1, 0x7fffffff];
const ranges = {
  candidateCutoff: cutoff, slotCutoff: cutoff, highBudget: budget, lowBudget: budget,
  integratedBudget: budget, dominanceBudget: budget, thresholdBudget: budget,
  probeBudget: budget, probeFullBudget: budget, probeSeedBudget: budget,
  probeSlotCutoff: depth, probeHardSlotCutoff: depth,
};

function integer(value, [min, max], name) {
  if (!Number.isInteger(value) || value < min || value > max) throw new RangeError(`invalid ${name}: expected integer ${min}..${max}`);
  return value;
}

export function validateStateBudget(value, name) {
  return integer(value, budget, name);
}

export function normalizeQualityTuning(value = {}) {
  if (!value || typeof value !== 'object' || ![Object.prototype, null].includes(Object.getPrototypeOf(value))) {
    throw new RangeError('invalid qualityTuning: expected a plain object');
  }
  const resolved = { ...DEFAULT_BOUNDED_QUALITY_TUNING, ...DEFAULT_OPTIMAL_PROBE_TUNING };
  for (const [key, field] of Object.entries(value)) {
    if (!Object.hasOwn(ranges, key)) throw new RangeError(`invalid qualityTuning field: ${key}`);
    if (field !== undefined) resolved[key] = integer(field, ranges[key], `qualityTuning.${key}`);
  }
  const integrated = resolved.integratedBudget;
  if (integrated !== undefined) {
    const scaled = (cap, divisor) => integrated === 0 ? 0 : Math.min(cap, Math.max(1, Math.floor(integrated / divisor)));
    if (value.dominanceBudget === undefined) resolved.dominanceBudget = scaled(resolved.dominanceBudget, 20);
    if (value.thresholdBudget === undefined) resolved.thresholdBudget = scaled(resolved.thresholdBudget, 10);
  }
  return resolved;
}

const SHORT_RUST_WORK_TARGET = 15_000_000_000;
const SHORT_RUST_MIN_STATES = 400_000;
const SHORT_RUST_MAX_STATES = 1_500_000;
const MEDIUM_RUST_WORK_TARGET = 110_000_000_000;
const MEDIUM_RUST_MIN_STATES = 400_000;
const MEDIUM_RUST_MAX_STATES = 3_500_000;

function workBudget(workTarget, entries, minStates, maxStates) {
  if (entries === 0) return maxStates;
  return Math.max(minStates, Math.min(maxStates, Math.floor(workTarget / entries)));
}

export function resolveCpsatHandoff(hardKernel, structure) {
  const { unforcedCandidates: u, unforcedSlots: d, entries } = structure ?? {};
  if (!Number.isSafeInteger(u) || u < 0 || !Number.isSafeInteger(d) || d < 0 || d > u ||
      !Number.isSafeInteger(entries) || entries < 0) {
    return { tier: 'long-rust', stateBudget: 10_000_000 };
  }
  if (u >= 650 && d >= 20) return { tier: 'direct-cpsat', stateBudget: 0 };
  if (u >= 350 && d >= 28) {
    return { tier: 'short-rust', stateBudget: workBudget(SHORT_RUST_WORK_TARGET, entries, SHORT_RUST_MIN_STATES, SHORT_RUST_MAX_STATES) };
  }
  if (!hardKernel && (d <= 18 || (u < 350 && d < 28))) return { tier: 'long-rust', stateBudget: 10_000_000 };
  return { tier: 'medium-rust', stateBudget: workBudget(MEDIUM_RUST_WORK_TARGET, entries, MEDIUM_RUST_MIN_STATES, MEDIUM_RUST_MAX_STATES) };
}

export function normalizeSizeSolver(value = 'auto') {
  if (typeof value === 'string') {
    const mode = value.trim().toLowerCase();
    if (['auto', 'rust', 'highs', 'cpsat'].includes(mode)) return mode;
  }
  const hint = String(value).trim().toLowerCase() === 'ortools' ? " (use 'cpsat' for OR-Tools CP-SAT)" : '';
  throw new RangeError('invalid sizeSolver: ' + String(value) + hint);
}

export function unforcedSlotCount(structure) {
  const n = structure?.candidates, k = structure?.coverSize, f = structure?.forcedCandidates;
  const valid = [n, k, f].every(Number.isInteger) && 0 <= f && f <= k && k <= n;
  return valid ? k - f : null;
}

export function decideOptimalProbe(hardKernel, structure, policy = DEFAULT_OPTIMAL_PROBE_TUNING, fixedBudget) {
  const d = unforcedSlotCount(structure);
  const validStructure = d !== null;
  const fullProbe = validStructure ? d <= (hardKernel ? policy.probeHardSlotCutoff : policy.probeSlotCutoff) : !hardKernel;
  const probeBudget = fixedBudget ?? (fullProbe ? policy.probeFullBudget : validStructure ? policy.probeSeedBudget : null);
  return Object.freeze({
    hardKernel: Boolean(hardKernel), validStructure, unforcedSlots: d,
    useProbe: probeBudget > 0, probeBudget,
    reason: fixedBudget !== undefined ? 'explicit-probe-budget' : !validStructure ? 'unknown-baseline' : fullProbe ? 'depth-full-probe' : 'depth-seed-probe',
  });
}

export function normalizeQualityMode(value = 'bounded') {
  const mode = String(value).trim().toLowerCase();
  if (!['bounded', 'optimal', 'refine'].includes(mode)) throw new RangeError(`invalid quality mode: ${value}`);
  return mode;
}

export function normalizeQualitySolver(value = 'auto') {
  const solver = String(value).trim().toLowerCase();
  if (!['auto', 'rust', 'integrated', 'threshold', 'cpsat'].includes(solver)) throw new RangeError(`invalid qualitySolver: ${value}`);
  return solver;
}

export function isOptimalQuality(quality) {
  return quality === 'optimal';
}

export function allowsSmallCoverShortcut(quality, qualitySolver) {
  return quality === 'bounded' || (quality === 'optimal' && ['auto', 'rust'].includes(qualitySolver));
}

export function resolveBoundedBudgets(parameters = DEFAULT_BOUNDED_QUALITY_TUNING) {
  return { parameters, explicit: parameters.integratedBudget !== undefined,
    integrated: parameters.integratedBudget ?? parameters.highBudget,
    dominance: parameters.dominanceBudget, threshold: parameters.thresholdBudget };
}

// F counts DISTINCT original singleton candidates, never kernel-forced IDs.
// With proven K, F <= K. Partial observations are bounds, not exact features.
export function selectBoundedBudget(prepared, K, budgets) {
  const S = prepared.keys.length;
  const result = (budget, reason, visitedRows = 0, lower = 0, exact = false) => ({
    budget, reason, candidates: S, coverSize: K, visitedRows, forcedLowerBound: lower, forcedUpperBound: exact ? lower : K,
    featuresComplete: exact, forcedCandidates: exact ? lower : null, unforcedCandidates: exact ? S - lower : null, unforcedSlots: exact ? K - lower : null,
  });
  if (budgets.explicit) return result(budgets.integrated, 'explicit-budget');
  const { candidateCutoff: u, slotCutoff: d, highBudget, lowBudget } = budgets.parameters;
  const cutoff = Math.max(S - u, K - d);
  if (cutoff < 0) return result(highBudget, 'size-upper-bound');
  if (cutoff >= K) return result(lowBudget, 'forced-cover-bound');
  const packed = numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null);
  const seen = new Uint8Array(S);
  let forcedCount = 0;
  let visited = 0;
  if (packed) {
    // Production packed CSR rows have unique candidate IDs per row.
    const { caseCount, offsets, ids } = packed;
    for (let r = 0; r < caseCount; r += 1) {
      const start = offsets[r];
      if (offsets[r + 1] - start !== 1) continue;
      const id = ids[start];
      if (seen[id]) continue;
      seen[id] = 1;
      forcedCount += 1;
      if (forcedCount > cutoff) {
        return result(highBudget, 'singleton-lower-bound', r + 1, forcedCount, r + 1 === caseCount);
      }
    }
    return result(lowBudget, 'singleton-complete', caseCount, forcedCount, true);
  }
  for (const row of prepared.cases) {
    visited += 1;
    if (row.length === 1) {
      const id = row[0][0];
      if (!seen[id]) { seen[id] = 1; forcedCount += 1; }
    }
    if (forcedCount > cutoff) return result(highBudget, 'singleton-lower-bound', visited, forcedCount, visited === prepared.cases.length);
  }
  return result(lowBudget, 'singleton-complete', visited, forcedCount, true);
}

export function computeMatrixFeatures(prepared, K) {
  const packed = numericPacked(prepared) ?? numericPacked(prepared.rawCases);
  const forced = new Set();
  if (packed) {
    for (let row = 0; row < packed.caseCount; row++) {
      const start = packed.offsets[row];
      if (packed.offsets[row + 1] === start + 1) forced.add(packed.ids[start]);
    }
  } else {
    for (const row of prepared.cases) if (row.length === 1) forced.add(row[0][0]);
  }
  const S = prepared.keys.length, F = forced.size;
  return { candidates: S, coverSize: K, forcedCandidates: F, unforcedCandidates: S - F, unforcedSlots: K - F };
}

export function createBoundedTelemetry(mode, qualityMode) {
  if (!mode) return null;
  const start = performance.now();
  const data = { schema: 1, qualityMode, telemetryMode: mode, hardKernel: null,
    appliedBudgets: { dominance: 0, integrated: 0, threshold: 0 }, stages: [] };
  return {
    data,
    begin: () => performance.now(),
    end(name, start, result = null, seedKeys = null, budget = null) {
      const ms = performance.now() - start;
      if (budget !== null) data.appliedBudgets[name] = budget;
      const stage = { name, ms, budget, completed: result?.completed ?? null, states: result?.searchedStates ?? null };
      if (name === 'refine') stage.passes = result?.passes ?? null;
      if (mode === 'trace') Object.assign(stage, { inputKeys: seedKeys, keys: result?.keys ?? null,
        qualityVector: result?.qualityVector ?? null });
      data.stages.push(stage);
    },
    finish(reason) { return { ...data, reason, totalMs: performance.now() - start }; },
  };
}

export function createOptimalTelemetry(options, winner = null) {
  const { probeSlotCutoff, probeHardSlotCutoff, probeFullBudget, probeSeedBudget } = { ...DEFAULT_OPTIMAL_PROBE_TUNING, ...options.qualityTuning };
  return {
    schema: 2, qualityMode: 'optimal', telemetryMode: options.telemetry,
    probeTuning: { probeSlotCutoff, probeHardSlotCutoff, probeFullBudget, probeSeedBudget },
    hardKernel: options.hardKernel ?? null,
    matrix: null,
    probe: { used: false, budget: null, completed: false, states: null, ms: null },
    threshold: { started: false, seedSource: null, states: null, ms: null, completed: false, stateBudget: null, budgetExhausted: false,
      stallRescued: false },
    cpsat: { handoffTier: null, started: false, seedSource: null,
      outcome: null, ms: null, retries: null, retriedStages: null, maxStageDeterministicTime: null },
    winner, totalMs: 0,
  };
}

// Shortcuts never enter a quality engine, but still describe the requested mode.
export function shortcutOptimalTelemetry(options, winner, ms = 0, prepared = null, coverSize = null) {
  if (!options.telemetry) return {};
  if (options.quality !== 'optimal') {
    const trace = createBoundedTelemetry(options.telemetry, options.quality);
    return { telemetry: { ...trace.finish(winner), totalMs: ms } };
  }
  const telemetry = createOptimalTelemetry(options, winner);
  if (options.telemetry === 'trace' && prepared) {
    telemetry.matrix = {
      ...computeMatrixFeatures(prepared, coverSize),
      rows: prepared.rawCases?.length ?? prepared.cases.length,
      entries: prepared.entryCount,
    };
  }
  telemetry.totalMs = ms;
  return { telemetry };
}

export function extractCoverOptions(input = {}) {
  const quality = normalizeQualityMode(input.quality);
  const qualitySolver = normalizeQualitySolver(input.qualitySolver);
  if (quality !== 'optimal' && qualitySolver !== 'auto') throw new RangeError('qualitySolver requires quality="optimal"');
  const { telemetry = false } = input;
  if (![false, 'timing', 'trace'].includes(telemetry)) throw new RangeError('telemetry must be false, timing or trace');
  const qualityTuning = normalizeQualityTuning(input.qualityTuning);
  return { sizeSolver: normalizeSizeSolver(input.sizeSolver), quality, qualitySolver, qualityTuning,
    boundedBudgets: resolveBoundedBudgets(qualityTuning), telemetry, signal: input.signal ?? null };
}

export function resolvePipelineOptions(options) {
  if (!options.boundedBudgets) return extractCoverOptions(options);
  const { sizeSolver = 'auto', quality = 'bounded', qualitySolver = 'auto', telemetry = false } = options;
  return { ...options, sizeSolver, quality, qualitySolver, telemetry };
}

export function buildCoverDiagnostics(minimal, { sizeSolver = 'auto', quality = 'bounded' } = {}) {
  const kernel = minimal?.kernelStats;
  return {
    size: {
      requested: minimal?.sizeRequested ?? sizeSolver, resolved: minimal?.sizeResolved ?? null,
      kernel: kernel?.cases == null ? null : { cases: kernel.cases, solutions: kernel.solutions, entries: kernel.entries },
    },
    quality: {
      mode: quality, solver: minimal?.resolvedQualitySolver ?? 'none', outcome: minimal?.qualityOutcome ?? 'empty',
      fellBack: minimal?.fellBack ?? false,
      budgets: quality === 'bounded' ? { dominance: minimal?.dominanceBudget ?? null,
        integrated: minimal?.integratedBudget ?? null, threshold: minimal?.thresholdBudget ?? null } : null,
      states: quality === 'bounded' ? { dominance: minimal?.dominanceStates ?? null,
        integrated: minimal?.integratedStates ?? null, threshold: minimal?.thresholdStates ?? null } : null,
    },
    telemetry: minimal?.telemetry ?? null,
  };
}
