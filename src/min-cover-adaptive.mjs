import { solveExactSecondaryAsync, normalizeSecondary } from "./min-cover-three-engine.mjs";
import {primaryRequest, selectPrimaryBackend, rustQualityCoverBackend} from "./primary-backend.mjs";
import {isORToolsSupported, solveORToolsCardinalityKernel} from "./ortools-min-cover.mjs";
import { minimumCover } from "./min-cover.mjs";
import { assertQualityProvider } from "./quality-contract.mjs";
import {
  isHardPrimaryKernel, kernelizeCardinality, prepareCoverageMatrix, primaryKernelStats,
  solvePreparedCardinalityKernel, solvePreparedRustCardinalityKernel,
  normalizePrimaryProof,
} from "./highs-cardinality.mjs";
import { refineMinimumCoverQuality } from "./min-cover-quality-refine.mjs";
import { DEFAULT_FAST_POLICY, resolveFastBudgets, selectFastBudget, createFastTelemetry } from './fast-budget-policy.mjs';
import { numericPrepared, numericPacked } from './numeric-cover-data.mjs';
import { WasmPcSolver } from './wasm-backend.mjs';
import { primaryKernelizePacked } from './pc-wasm-min-cover.mjs';

// Release 2.1: ordinary fixed-K quality uses canonical-style integrated
// BestSetSearch with a deterministic state budget. Fast falls back to 2x2 on
// budget exhaustion; True falls back to the sequential-threshold exact prover.
export const FAST_EXACT_STATE_BUDGET = 100000;
// Fast-only grace budget for the sequential-threshold exact prover after the
// integrated fixed-K probe exhausts its budget. Keep this separate from the
// exact=True integrated probe budget so improving Fast does not slow exact mode.
export const FAST_THRESHOLD_GRACE_STATE_BUDGET = 5000;
// Unproven preview incumbents are discarded.
export const FAST_DOMINANCE_PREVIEW_STATE_BUDGET = 2500;
// Dominance preprocessing is quadratic in the raw candidate set. Restrict the
// speculative preview to already-compact primary kernels; larger non-hard
// kernels keep the historical Fast path with zero preview overhead.
export const FAST_DOMINANCE_PREVIEW_MAX_KERNEL_ENTRIES = 512;
// Dominance compares candidate pairs, so raw candidate count matters even when
// cardinality kernelization collapses the primary model aggressively. Keep the
// speculative preview out of large-S matrices where O(S^2 * N) preprocessing
// could cost more than the historical Fast search it is meant to accelerate.
export const FAST_DOMINANCE_PREVIEW_MAX_CANDIDATES = 256;
// Bound the temporary Rust quality matrix used by dominance (u32 per cell).
// This keeps speculative memory/preprocessing cost predictable even when an
// aggressively reduced primary kernel came from a very large raw matrix.
export const FAST_DOMINANCE_PREVIEW_MAX_MATRIX_CELLS = 1500000;

export function normalizeUseHiGHS(value = "auto") {
  if (value === true || value === false || value === "auto") return value;
  if (typeof value === "string") {
    const normalized = value.trim().toLowerCase();
    if (normalized === "true") return true;
    if (normalized === "false") return false;
    if (normalized === "auto") return "auto";
  }
  throw new Error(`invalid UseHiGHS value: ${String(value)}`);
}

export function normalizeExactHumanQuality(value = "fast") {
  if (value === true) return "true";
  if (value === false || value == null) return "fast";
  if (typeof value === "string") {
    const normalized = value.trim().toLowerCase();
    if (normalized === "true" || normalized === "exact") return "true";
    if (normalized === "2x2") return "2x2";
    if (normalized === "fast" || normalized === "false" || normalized === "auto") return "fast";
  }
  throw new Error(`invalid exactHumanQuality value: ${String(value)}`);
}

export function resolveUseHiGHS(prepared, requested = "auto", primaryKernel = null) {
  const normalized = normalizeUseHiGHS(requested);
  if (normalized !== "auto") return normalized;
  const kernel = primaryKernel ?? kernelizeCardinality(
    prepared.primaryCases ?? prepared.cases.map((row) => row.map(([id]) => id)),
    prepared.keys.length,
  );
  // A fully solved kernel needs neither Rust search nor HiGHS MIP.
  if (!kernel.cases.length) return false;
  return selectPrimaryBackend(kernel, "auto", {ortoolsAvailable: isORToolsSupported()}) === "highs";
}


function candidateCountUpTo(coverage, limit) {
  const prepared = numericPrepared(coverage);
  if (prepared) return prepared.keys.length;
  const keys = new Set();
  for (const solutions of coverage.values()) {
    for (const key of solutions ?? []) {
      keys.add(key);
      if (keys.size > limit) return keys.size;
    }
  }
  return keys.size;
}

export async function minimumCoverAdaptiveAsync(coverage, {
  qualityFor = null,
  solver = null,
  exactQuality = "true",
  primary: primaryOption = undefined, Primary = undefined,
  useHiGHS = "auto",
  fastStateBudget = undefined,
  fastPolicy = DEFAULT_FAST_POLICY, fastPreviewBudget = undefined, fastGraceBudget = undefined, fastDiagnostics = false,
  tinyExactMaxCandidates = 48,
  primaryProof = "standard",
  deferExactSecondary = null,
  signal = null,
  secondary = 'auto',
} = {}) {
  signal?.throwIfAborted();
  secondary = normalizeSecondary(secondary);
  normalizePrimaryProof(primaryProof);
  assertQualityProvider(qualityFor);
  const qualityMode = normalizeExactHumanQuality(exactQuality);
  const requestedPrimary = primaryRequest({primary: primaryOption, Primary, useHiGHS});
  const requested = requestedPrimary === "highs" ? true : requestedPrimary === "rust" ? false : "auto";
  const tinyLimit = Math.max(0, Math.floor(Number(tinyExactMaxCandidates) || 0));
  if (qualityMode !== '2x2' && ['auto', 'rust'].includes(secondary) && requestedPrimary === "auto" && tinyLimit > 0 && candidateCountUpTo(coverage, tinyLimit) <= tinyLimit) {
    const telemetry = createFastTelemetry(fastDiagnostics, fastPolicy);
    const start = telemetry?.begin();
    const legacy = minimumCover(coverage, { qualityFor, solver });
    telemetry?.end('tiny', start, legacy);
    const hasQuality = qualityFor !== null;
    return {
      ...legacy,
      backend: "rust-legacy",
      cardinalityBackend: hasQuality ? "rust-legacy-integrated" : "rust-legacy-cardinality",
      qualityBackend: hasQuality ? "rust-legacy-exact" : "none",
      qualityExact: true,
      primaryRequested: requestedPrimary, primaryResolved: "rust", useHiGHSRequested: requested,
      useHiGHSResolved: false,
      minimumCoverKernelCases: null,
      minimumCoverKernelSolutions: null,
      minimumCoverKernelEntries: null,
      primarySearchedStates: legacy.searchedStates ?? 0,
      qualitySearchedStates: hasQuality ? legacy.searchedStates ?? 0 : 0,
      fastProbeBudget: hasQuality && qualityMode === "fast" ? fastStateBudget ?? FAST_EXACT_STATE_BUDGET : null,
      fastProbeStates: 0,
      fastFallback: false,
      fastDecision: hasQuality ? "tiny-legacy-exact" : "cardinality-only",
      qualityDecision: hasQuality ? "tiny-legacy-exact" : "cardinality-only",
      fastTelemetry: telemetry?.finish('tiny-legacy-exact') ?? null,
    };
  }
  return minimumCoverAsync(coverage, {
    qualityFor,
    solver,
    exactQuality: qualityMode,
    primary: requestedPrimary,
    useHiGHS: requested,
    fastStateBudget,
    fastPolicy, fastPreviewBudget, fastGraceBudget, fastDiagnostics,
    primaryProof,
    deferExactSecondary,
    signal,
    secondary,
  });
}

export async function minimumCoverAsync(coverage, {
  qualityFor = null,
  solver = null,
  exactQuality = "fast",
  primary: primaryOption = undefined, Primary = undefined,
  useHiGHS = "auto",
  fastStateBudget = undefined,
  fastPolicy = DEFAULT_FAST_POLICY, fastPreviewBudget = undefined, fastGraceBudget = undefined, fastDiagnostics = false,
  primaryProof = "standard",
  deferExactSecondary = null,
  signal = null,
  secondary = 'auto',
} = {}) {
  signal?.throwIfAborted();
  secondary = normalizeSecondary(secondary);
  normalizePrimaryProof(primaryProof);
  assertQualityProvider(qualityFor);
  const qualityMode = normalizeExactHumanQuality(exactQuality);
  const budgets = qualityMode === 'fast' ? resolveFastBudgets({ fastStateBudget, fastPolicy, fastPreviewBudget, fastGraceBudget }) : null;
  const telemetry = createFastTelemetry(fastDiagnostics, fastPolicy);
  let stageStart = telemetry?.begin();
  const prepared = prepareCoverageMatrix(coverage, qualityFor);
  telemetry?.end('prepare', stageStart);
  const requestedPrimary = primaryRequest({primary: primaryOption, Primary, useHiGHS});
  const requested = requestedPrimary === "highs" ? true : requestedPrimary === "rust" ? false : "auto";
  const packed = numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null);
  const caseCount = packed ? packed.caseCount : prepared.cases.length;
  if (!caseCount) {
    return {
      count: 0, keys: [], qualityVector: [], searchedStates: 0,
      backend: "kernel", cardinalityBackend: "kernel",
      qualityBackend: qualityFor === null ? "none" : qualityMode === "true" ? "rust-quality-bnb" : "fast-exact-probe",
      qualityExact: true, primaryRequested: requestedPrimary, primaryResolved: "kernel", useHiGHSRequested: requested, useHiGHSResolved: false,
      fastProbeBudget: qualityFor !== null && qualityMode === "fast" ? budgets.integrated : null,
      fastProbeStates: 0, fastFallback: false,
      fastTelemetry: telemetry?.finish('empty') ?? null,
    };
  }

  stageStart = telemetry?.begin();
  const usePackedKernel = packed
    && solver instanceof WasmPcSolver
    && solver.primaryKernelize === WasmPcSolver.prototype.primaryKernelize;
  let primaryKernel = usePackedKernel
    ? primaryKernelizePacked(solver, packed, prepared.keys.length)
    : null;
  if (!primaryKernel) {
    const primaryCases = prepared.primaryCases ?? prepared.cases.map((row) => row.map(([id]) => id));
    primaryKernel = solver?.primaryKernelize?.(primaryCases, prepared.keys.length)
      ?? kernelizeCardinality(primaryCases, prepared.keys.length);
  }
  const primaryHard = isHardPrimaryKernel(primaryKernel);
  const resolved = selectPrimaryBackend(primaryKernel, requestedPrimary, {
    ortoolsAvailable: isORToolsSupported(),
  });
  const kernelStats = primaryKernelStats(primaryKernel);
  const primary = resolved === "ortools"
    ? await solveORToolsCardinalityKernel(primaryKernel, { signal })
    : resolved === "highs"
      ? await solvePreparedCardinalityKernel(primaryKernel, { primaryProof })
      : solvePreparedRustCardinalityKernel(prepared, primaryKernel, solver);
  const primaryKeys = primary.selected.map((id) => prepared.keys[id]);
  telemetry?.end('primary', stageStart, { ...primary, keys: primaryKeys });
  signal?.throwIfAborted();

  if (qualityFor === null) {
    return {
      count: primary.count,
      keys: primaryKeys,
      qualityVector: [],
      searchedStates: primary.searchedStates ?? 0,
      backend: primary.backend,
      cardinalityBackend: primary.backend,
      qualityBackend: "none",
      qualityExact: true,
      primaryRequested: requestedPrimary, primaryResolved: primary.backend,
      useHiGHSRequested: requested,
      useHiGHSResolved: primary.backend === "highs",
      minimumCoverKernelCases: kernelStats.cases,
      minimumCoverKernelSolutions: kernelStats.solutions,
      minimumCoverKernelEntries: kernelStats.entries,
      primarySearchedStates: primary.searchedStates ?? 0,
      qualitySearchedStates: 0,
      fastProbeBudget: null,
      fastProbeStates: 0,
      fastFallback: false,
      fastDecision: "cardinality-only",
      qualityDecision: "cardinality-only",
    };
  }

  if (qualityMode === "true") {
    const context = { primary, primaryKeys, primaryHard, requestedPrimary, requested, kernelStats, secondary };
    if (deferExactSecondary && !deferExactSecondary.onlyHeavy) return deferExactSecondary(prepared, context);
    if (deferExactSecondary) return solveExactSecondaryAsync(coverage, { ...context, solver, qualityFor, signal,
      deferThreshold: job => deferExactSecondary(prepared, job) });
    return solveExactSecondaryAsync(coverage, { ...context, solver, qualityFor, signal });
  }

  if (qualityMode === '2x2' || primaryHard) {
    stageStart = telemetry?.begin();
    const refined = solver?.refineMinimumCoverQuality?.(prepared, primary.selected)
      ?? refineMinimumCoverQuality(prepared, primary.selected);
    telemetry?.end('refine', stageStart, { ...refined, keys: refined.selected.map(id => prepared.keys[id]) }, primaryKeys);
    return {
      count: primary.count,
      keys: refined.selected.map((id) => prepared.keys[id]),
      qualityVector: refined.qualityVector,
      searchedStates: primary.searchedStates ?? 0,
      backend: primary.backend,
      cardinalityBackend: primary.backend,
      qualityBackend: "fast-2x2",
      qualityExact: false,
      primaryRequested: requestedPrimary, primaryResolved: primary.backend,
      useHiGHSRequested: requested,
      useHiGHSResolved: primary.backend === "highs",
      minimumCoverKernelCases: kernelStats.cases,
      minimumCoverKernelSolutions: kernelStats.solutions,
      minimumCoverKernelEntries: kernelStats.entries,
      primarySearchedStates: primary.searchedStates ?? 0,
      qualitySearchedStates: 0,
      fastProbeBudget: qualityMode === '2x2' ? null : budgets.integrated,
      fastProbeStates: 0,
      fastFallback: qualityMode !== '2x2',
      fastDecision: qualityMode === '2x2' ? "explicit-2x2" : "primary-hard",
      qualityRefinementPasses: refined.passes,
      fastTelemetry: telemetry?.finish(qualityMode === '2x2' ? 'explicit-2x2' : 'primary-hard') ?? null,
    };
  }

  const session = solver?.createMinimumCoverAtCountSession?.(coverage, { qualityFor, prepared });
  const releaseProbes = () => session?.close();
  try {
    return solveFastQuality({
      prepared, primary, primaryKeys, requestedPrimary, requested, kernelStats,
      budgets, telemetry, qualityFor, releaseProbes, solver,
      probeAtCount: session
        ? (count, options) => session.minimumCoverAtCount(count, options)
        : (count, options) => solver?.minimumCoverAtCount?.(coverage, count, options),
    });
  } finally {
    releaseProbes();
  }
}

function solveFastQuality({ prepared, primary, primaryKeys, requestedPrimary, requested,
  kernelStats, budgets, telemetry, qualityFor, probeAtCount, releaseProbes, solver }) {
  let stageStart;
  let budget = budgets.integrated;

  // Candidate dominance changes bounded traversal; accept only completed proof.
  const caseCount = (numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null))?.caseCount
    ?? prepared.cases.length;
  const dominancePreviewEligible = kernelStats.entries <= FAST_DOMINANCE_PREVIEW_MAX_KERNEL_ENTRIES
    && prepared.keys.length <= FAST_DOMINANCE_PREVIEW_MAX_CANDIDATES
    && prepared.keys.length * caseCount <= FAST_DOMINANCE_PREVIEW_MAX_MATRIX_CELLS;
  const dominancePreviewBudget = dominancePreviewEligible
    ? budgets.preview
    : null;
  stageStart = telemetry?.begin();
  const dominancePreview = dominancePreviewBudget > 0
    ? probeAtCount(primary.count, {
      qualityFor,
      seedKeys: primaryKeys,
      stateBudget: dominancePreviewBudget,
      integrated: true,
      dominance: true,
    })
    : null;
  if (dominancePreview) telemetry?.end('preview', stageStart, dominancePreview, primaryKeys, dominancePreviewBudget);
  if (dominancePreview?.completed
      && Number.isFinite(dominancePreview.count)
      && dominancePreview.count === primary.count) {
    return {
      ...dominancePreview,
      searchedStates: (primary.searchedStates ?? 0) + (dominancePreview.searchedStates ?? 0),
      backend: rustQualityCoverBackend(primary.backend),
      cardinalityBackend: primary.backend,
      qualityBackend: "fast-dominance-exact",
      qualityExact: true,
      primaryRequested: requestedPrimary, primaryResolved: primary.backend,
      useHiGHSRequested: requested,
      useHiGHSResolved: primary.backend === "highs",
      minimumCoverKernelCases: kernelStats.cases,
      minimumCoverKernelSolutions: kernelStats.solutions,
      minimumCoverKernelEntries: kernelStats.entries,
      primarySearchedStates: primary.searchedStates ?? 0,
      qualitySearchedStates: dominancePreview.searchedStates ?? 0,
      fastDominancePreviewBudget: dominancePreviewBudget,
      fastDominancePreviewStates: dominancePreview.searchedStates ?? 0,
      fastProbeBudget: budget,
      fastProbeStates: 0,
      fastFallback: false,
      fastDecision: "dominance-preview-exact",
      fastTelemetry: telemetry?.finish('dominance-preview-exact') ?? null,
    };
  }

  stageStart = telemetry?.begin();
  const selection = selectFastBudget(prepared, primary.count, budgets);
  budget = selection.budget;
  if (telemetry) telemetry.data.selection = selection;
  telemetry?.end('features', stageStart);
  const integratedSeedKeys = primaryKeys;
  if (telemetry) telemetry.data.previewSeedUsed = integratedSeedKeys !== primaryKeys;
  stageStart = telemetry?.begin();
  const probe = budget > 0 ? probeAtCount(primary.count, {
    qualityFor, seedKeys: integratedSeedKeys, stateBudget: budget, integrated: true,
  }) : null;
  if (probe) telemetry?.end('integrated', stageStart, probe, integratedSeedKeys, budget);
  if (probe?.completed && Number.isFinite(probe.count) && probe.count === primary.count) {
    return {
      ...probe,
      searchedStates: (primary.searchedStates ?? 0) + (dominancePreview?.searchedStates ?? 0) + (probe.searchedStates ?? 0),
      backend: rustQualityCoverBackend(primary.backend),
      cardinalityBackend: primary.backend,
      qualityBackend: "fast-integrated-exact",
      qualityExact: true,
      primaryRequested: requestedPrimary, primaryResolved: primary.backend,
      useHiGHSRequested: requested,
      useHiGHSResolved: primary.backend === "highs",
      minimumCoverKernelCases: kernelStats.cases,
      minimumCoverKernelSolutions: kernelStats.solutions,
      minimumCoverKernelEntries: kernelStats.entries,
      primarySearchedStates: primary.searchedStates ?? 0,
      qualitySearchedStates: (dominancePreview?.searchedStates ?? 0) + (probe.searchedStates ?? 0),
      fastDominancePreviewBudget: dominancePreviewBudget,
      fastDominancePreviewStates: dominancePreview?.searchedStates ?? 0,
      fastProbeBudget: budget,
      fastProbeStates: probe.searchedStates ?? 0,
      fastFallback: false,
      fastDecision: "integrated-exact",
      fastTelemetry: telemetry?.finish('integrated-exact') ?? null,
    };
  }

  // The integrated search and the sequential-threshold prover have very
  // different hard cases. A small bounded threshold pass can often finish
  // exactly after the integrated probe times out, and is cheaper than spending
  // the same extra states on the integrated tree. Scale the grace down when a
  // caller deliberately requests a tiny Fast budget (tests/custom callers).
  const thresholdGraceBudget = budgets.grace;
  const thresholdSeedKeys = probe?.keys?.length === primary.count ? probe.keys : integratedSeedKeys;
  stageStart = telemetry?.begin();
  const thresholdProbe = thresholdGraceBudget > 0 ? probeAtCount(primary.count, {
    qualityFor,
    seedKeys: thresholdSeedKeys,
    stateBudget: thresholdGraceBudget,
    integrated: false,
  }) : null;
  if (thresholdProbe) telemetry?.end('grace', stageStart, thresholdProbe, thresholdSeedKeys, thresholdGraceBudget);
  if (thresholdProbe?.completed
      && Number.isFinite(thresholdProbe.count)
      && thresholdProbe.count === primary.count) {
    return {
      ...thresholdProbe,
      searchedStates: (primary.searchedStates ?? 0) + (dominancePreview?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe.searchedStates ?? 0),
      backend: rustQualityCoverBackend(primary.backend),
      cardinalityBackend: primary.backend,
      qualityBackend: "fast-threshold-exact",
      qualityExact: true,
      primaryRequested: requestedPrimary, primaryResolved: primary.backend,
      useHiGHSRequested: requested,
      useHiGHSResolved: primary.backend === "highs",
      minimumCoverKernelCases: kernelStats.cases,
      minimumCoverKernelSolutions: kernelStats.solutions,
      minimumCoverKernelEntries: kernelStats.entries,
      primarySearchedStates: primary.searchedStates ?? 0,
      qualitySearchedStates: (dominancePreview?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe.searchedStates ?? 0),
      fastDominancePreviewBudget: dominancePreviewBudget,
      fastDominancePreviewStates: dominancePreview?.searchedStates ?? 0,
      fastProbeBudget: budget,
      fastProbeStates: probe?.searchedStates ?? 0,
      fastThresholdBudget: thresholdGraceBudget,
      fastThresholdStates: thresholdProbe.searchedStates ?? 0,
      fastFallback: false,
      fastDecision: "threshold-exact-after-integrated-budget",
      fastTelemetry: telemetry?.finish('threshold-exact-after-integrated-budget') ?? null,
    };
  }

  // Release retained WASM input before allocating the refine working set.
  releaseProbes();
  const fallbackKeys = thresholdProbe?.keys?.length === primary.count
    ? thresholdProbe.keys
    : thresholdSeedKeys;
  const idByKey = prepared.keyIndex ?? new Map(prepared.keys.map((key, id) => [key, id]));
  const fallbackIds = fallbackKeys.map((key) => idByKey.get(key));
  if (fallbackIds.some((id) => id === undefined)) {
    throw new Error("Fast fixed-K probe returned an unknown candidate");
  }
  stageStart = telemetry?.begin();
  const refined = solver?.refineMinimumCoverQuality?.(prepared, fallbackIds)
    ?? refineMinimumCoverQuality(prepared, fallbackIds);
  telemetry?.end('refine', stageStart, { ...refined, keys: refined.selected.map(id => prepared.keys[id]) }, fallbackKeys);
  const fallbackDecision = 'integrated-budget-exceeded';
  return {
    count: primary.count,
    keys: refined.selected.map((id) => prepared.keys[id]),
    qualityVector: refined.qualityVector,
    searchedStates: (primary.searchedStates ?? 0) + (dominancePreview?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe?.searchedStates ?? 0),
    backend: primary.backend,
    cardinalityBackend: primary.backend,
    qualityBackend: "fast-2x2",
    qualityExact: false,
    primaryRequested: requestedPrimary, primaryResolved: primary.backend,
    useHiGHSRequested: requested,
    useHiGHSResolved: primary.backend === "highs",
    minimumCoverKernelCases: kernelStats.cases,
    minimumCoverKernelSolutions: kernelStats.solutions,
    minimumCoverKernelEntries: kernelStats.entries,
    primarySearchedStates: primary.searchedStates ?? 0,
    qualitySearchedStates: (dominancePreview?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe?.searchedStates ?? 0),
    fastDominancePreviewBudget: dominancePreviewBudget,
    fastDominancePreviewStates: dominancePreview?.searchedStates ?? 0,
    fastProbeBudget: budget,
    fastProbeStates: probe?.searchedStates ?? 0,
    fastThresholdBudget: thresholdGraceBudget,
    fastThresholdStates: thresholdProbe?.searchedStates ?? 0,
    fastFallback: true,
    fastDecision: fallbackDecision,
    qualityRefinementPasses: refined.passes,
    fastTelemetry: telemetry?.finish(fallbackDecision) ?? null,
  };
}
