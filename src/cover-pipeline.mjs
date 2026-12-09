import { solveOptimalQualityAsync } from "./cover-quality-optimal.mjs";
import { selectSizeSolver, isHardCoverKernel, coverKernelStats, solveKernelSizeWithRust } from "./cover-size-solver.mjs";
import {isCpsatSupported, solveKernelSizeWithCpsat} from "./cpsat-size-solver.mjs";
import { assertQualityProvider } from "./pc-wasm-abi.mjs";
import { solveKernelSizeWithHighs } from './highs-size-solver.mjs';
import {
  resolvePipelineOptions, selectBoundedBudget, createBoundedTelemetry, createOptimalTelemetry, computeMatrixFeatures,
  shortcutOptimalTelemetry, allowsSmallCoverShortcut, isOptimalQuality, DOMINANCE_STAGE_LIMITS,
} from './cover-policy.mjs';
import { prepareCoverageMatrix, buildCoverResult, numericPrepared, numericPacked } from './cover-matrix.mjs';
import { WasmPcSolver } from './pc-wasm-backend.mjs';
import { kernelizeCoverPacked } from './pc-wasm-cover.mjs';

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

export async function solveMinimumCoverAsync(coverage, options = {}) {
  const { emitProgress, qualityFor = null, solver, smallExactMaxCandidates = 48, signal } = options;
  signal?.throwIfAborted();
  assertQualityProvider(qualityFor);
  const coverOptions = resolvePipelineOptions(options);
  const { sizeSolver: requestedSizeSolver, quality, qualitySolver, telemetry: telemetryMode, boundedBudgets: budgets } = coverOptions;
  const optimal = isOptimalQuality(quality);
  const smallLimit = Math.max(0, Math.floor(Number(smallExactMaxCandidates) || 0));
  if (allowsSmallCoverShortcut(quality, qualitySolver) && requestedSizeSolver === "auto" && smallLimit > 0 && candidateCountUpTo(coverage, smallLimit) <= smallLimit) {
    emitProgress?.('cover-size');
    const telemetry = optimal ? null : createBoundedTelemetry(telemetryMode, quality);
    const optimalStart = telemetryMode && optimal ? performance.now() : null;
    const start = telemetry?.begin();
    const direct = qualityFor === null
      ? solver?.solveCoverSize?.(coverage)
      : solver?.solveCover?.(coverage, { qualityFor });
    if (!direct) throw new Error("Rust cover solver is unavailable");
    telemetry?.end('small', start, direct);
    const traceMatrix = telemetryMode === 'trace' ? prepareCoverageMatrix(coverage, qualityFor) : null;
    if (telemetry && traceMatrix) telemetry.data.matrix = computeMatrixFeatures(traceMatrix, direct.count);
    const hasQuality = qualityFor !== null;
    return buildCoverResult(direct, {
      resolvedQualitySolver: hasQuality && direct.count > 0 ? "rust-combined" : "none",
      sizeRequested: requestedSizeSolver, sizeResolved: "rust",
      kernelStats: { cases: null, solutions: null, entries: null },
      sizeSearchedStates: direct.searchedStates ?? 0,
      qualitySearchedStates: hasQuality ? direct.searchedStates ?? 0 : 0,
      integratedBudget: hasQuality && quality === 'bounded' ? budgets.integrated : null,
      integratedStates: 0,
      fellBack: false,
      qualityOutcome: direct.count === 0 ? "empty" : hasQuality ? "small-exact" : "size-only",
      telemetry: telemetry?.finish(direct.count === 0 ? 'empty' : hasQuality ? 'small-exact' : 'size-only') ?? null,
      ...(optimalStart !== null ? shortcutOptimalTelemetry(
        coverOptions, direct.count === 0 ? 'empty' : 'small', performance.now() - optimalStart, traceMatrix, direct.count) : {}),
    });
  }
  return solveStagedCoverAsync(coverage, { ...options, ...coverOptions });
}

export async function solveStagedCoverAsync(coverage, options = {}) {
  const { emitProgress, qualityFor = null, solver, deferOptimalQuality = null,
    qualityBatch, transferThresholdMatrix = false, signal } = options;
  signal?.throwIfAborted();
  assertQualityProvider(qualityFor);
  const coverOptions = resolvePipelineOptions(options);
  const { sizeSolver: requestedSizeSolver, quality, qualitySolver, telemetry: telemetryMode, boundedBudgets: budgets } = coverOptions;
  const optimal = isOptimalQuality(quality);
  const telemetry = optimal ? null : createBoundedTelemetry(telemetryMode, quality);
  let stageStart = telemetry?.begin();
  emitProgress?.('cover-size');
  const prepared = prepareCoverageMatrix(coverage, qualityFor);
  telemetry?.end('prepare', stageStart);
  const packed = numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null);
  const caseCount = packed ? packed.caseCount : prepared.cases.length;
  if (!caseCount) {
    if (telemetry?.data.telemetryMode === 'trace') telemetry.data.matrix = computeMatrixFeatures(prepared, 0);
    return buildCoverResult({ count: 0, keys: [], qualityVector: [], searchedStates: 0 }, {
      sizeResolved: "kernel", qualityOutcome: "empty",
      resolvedQualitySolver: "none",
      sizeRequested: requestedSizeSolver,
      integratedBudget: qualityFor !== null && quality === 'bounded' ? budgets.integrated : null,
      integratedStates: 0, fellBack: false,
      telemetry: telemetry?.finish('empty') ?? null,
      ...(optimal ? shortcutOptimalTelemetry(coverOptions, 'empty') : {}),
    });
  }

  stageStart = telemetry?.begin();
  const usePackedKernel = packed
    && solver instanceof WasmPcSolver
    && solver.kernelizeCover === WasmPcSolver.prototype.kernelizeCover;
  let coverKernel = usePackedKernel
    ? kernelizeCoverPacked(solver, packed, prepared.keys.length)
    : null;
  if (!coverKernel) {
    const sizeCases = prepared.sizeCases ?? prepared.cases.map((row) => row.map(([id]) => id));
    coverKernel = solver?.kernelizeCover?.(sizeCases, prepared.keys.length);
    if (!coverKernel) throw new Error("Rust cover kernelization is unavailable");
  }
  const hardKernel = isHardCoverKernel(coverKernel);
  if (telemetry) telemetry.data.hardKernel = hardKernel;
  const resolved = selectSizeSolver(coverKernel, requestedSizeSolver, {
    cpsatAvailable: isCpsatSupported(),
  });
  const kernelStats = coverKernelStats(coverKernel);
  const size = resolved === "cpsat"
    ? await solveKernelSizeWithCpsat(coverKernel, { signal })
    : resolved === "highs"
      ? await solveKernelSizeWithHighs(coverKernel)
      : solveKernelSizeWithRust(prepared, coverKernel, solver);
  const sizeKeys = size.selected.map((id) => prepared.keys[id]);
  if (telemetry?.data.telemetryMode === 'trace') telemetry.data.matrix = computeMatrixFeatures(prepared, size.count);
  telemetry?.end('cover-size', stageStart, { ...size, keys: sizeKeys });
  signal?.throwIfAborted();
  const coverContext = { size, requestedSizeSolver, kernelStats };

  if (qualityFor === null) {
    return buildCoverResult({
      count: size.count,
      keys: sizeKeys,
      qualityVector: [],
      searchedStates: size.searchedStates ?? 0,
    }, {
      resolvedQualitySolver: "none",
      qualitySearchedStates: 0,
      integratedBudget: null,
      integratedStates: 0,
      fellBack: false,
      qualityOutcome: "size-only",
      telemetry: telemetry?.finish('size-only') ?? (telemetryMode ? createOptimalTelemetry(coverOptions) : null),
    }, coverContext);
  }

  if (optimal) {
    const context = { size, sizeKeys, hardKernel, requestedSizeSolver, kernelStats, qualitySolver, emitProgress,
      qualityTuning: coverOptions.qualityTuning, telemetry: telemetryMode };
    if (deferOptimalQuality) return deferOptimalQuality(prepared, context);
    return solveOptimalQualityAsync(coverage, { ...context, solver, qualityFor, signal, qualityBatch, transferThresholdMatrix });
  }

  const explicitRefine = quality === 'refine';
  if (explicitRefine || hardKernel) {
    emitProgress?.('quality-solve');
    stageStart = telemetry?.begin();
    const refined = refineQuality(solver, prepared, size.selected);
    telemetry?.end('refine', stageStart, { ...refined, keys: refined.selected.map(id => prepared.keys[id]) }, sizeKeys);
    return buildCoverResult({
      count: size.count,
      keys: refined.selected.map((id) => prepared.keys[id]),
      qualityVector: refined.qualityVector,
      searchedStates: size.searchedStates ?? 0,
    }, {
      resolvedQualitySolver: "refine-2x2",
      qualityProven: false,
      qualitySearchedStates: 0,
      integratedBudget: explicitRefine ? null : budgets.integrated,
      integratedStates: 0,
      fellBack: !explicitRefine,
      qualityOutcome: explicitRefine ? "refined-explicit" : "refined-hard-kernel",
      qualityRefinementPasses: refined.passes,
      telemetry: telemetry?.finish(explicitRefine ? 'refined-explicit' : 'refined-hard-kernel') ?? null,
    }, coverContext);
  }

  const session = solver?.createQualityCoverSession?.(coverage, { qualityFor, prepared });
  const releaseProbes = () => session?.close();
  try {
    return solveBoundedQuality({
      prepared, coverContext, sizeKeys,
      budgets, telemetry, qualityFor, releaseProbes, solver, emitProgress,
      probeAtCount: session
        ? (count, options) => session.solveQualityAtSize(count, options)
        : (count, options) => solver?.solveQualityAtSize?.(coverage, count, options),
    });
  } finally {
    releaseProbes();
  }
}

function refineQuality(solver, prepared, selected) {
  const refined = solver.refineCoverQuality?.(prepared, selected);
  if (!refined) throw new Error("Rust cover quality refinement failed");
  return refined;
}

function solveBoundedQuality({ prepared, coverContext, sizeKeys,
  budgets, telemetry, qualityFor, probeAtCount, releaseProbes, solver, emitProgress }) {
  const { size, kernelStats } = coverContext;
  let stageStart;
  let budget = budgets.integrated;

  // Candidate dominance changes bounded traversal; accept only completed proof.
  const caseCount = (numericPacked(prepared) ?? (prepared.rawCases ? numericPacked(prepared.rawCases) : null))?.caseCount
    ?? prepared.cases.length;
  const limits = DOMINANCE_STAGE_LIMITS;
  const dominanceEligible = kernelStats.entries <= limits.maxKernelEntries
    && prepared.keys.length <= limits.maxCandidates
    && prepared.keys.length * caseCount <= limits.maxMatrixCells;
  const dominanceStageBudget = dominanceEligible
    ? budgets.dominance
    : null;
  stageStart = telemetry?.begin();
  if (dominanceStageBudget > 0 || budgets.integrated > 0 || budgets.threshold > 0) emitProgress?.('quality-probe');
  const dominanceProbe = dominanceStageBudget > 0
    ? probeAtCount(size.count, {
      qualityFor,
      seedKeys: sizeKeys,
      stateBudget: dominanceStageBudget,
      integrated: true,
      dominance: true,
    })
    : null;
  if (dominanceProbe) telemetry?.end('dominance', stageStart, dominanceProbe, sizeKeys, dominanceStageBudget);
  if (dominanceProbe?.completed
      && Number.isFinite(dominanceProbe.count)
      && dominanceProbe.count === size.count) {
    return buildCoverResult({
      ...dominanceProbe,
      searchedStates: (size.searchedStates ?? 0) + (dominanceProbe.searchedStates ?? 0),
    }, {
      resolvedQualitySolver: "rust-dominance",
      qualitySearchedStates: dominanceProbe.searchedStates ?? 0,
      dominanceBudget: dominanceStageBudget,
      dominanceStates: dominanceProbe.searchedStates ?? 0,
      integratedBudget: budget,
      integratedStates: 0,
      fellBack: false,
      qualityOutcome: "dominance-proven",
      telemetry: telemetry?.finish('dominance-proven') ?? null,
    }, coverContext);
  }

  stageStart = telemetry?.begin();
  const selection = selectBoundedBudget(prepared, size.count, budgets);
  budget = selection.budget;
  if (telemetry) telemetry.data.budgetSelection = selection;
  telemetry?.end('features', stageStart);
  const integratedSeedKeys = sizeKeys;
  stageStart = telemetry?.begin();
  const probe = budget > 0 ? probeAtCount(size.count, {
    qualityFor, seedKeys: integratedSeedKeys, stateBudget: budget, integrated: true,
  }) : null;
  if (probe) telemetry?.end('integrated', stageStart, probe, integratedSeedKeys, budget);
  if (probe?.completed && Number.isFinite(probe.count) && probe.count === size.count) {
    return buildCoverResult({
      ...probe,
      searchedStates: (size.searchedStates ?? 0) + (dominanceProbe?.searchedStates ?? 0) + (probe.searchedStates ?? 0),
    }, {
      resolvedQualitySolver: "rust-integrated",
      qualitySearchedStates: (dominanceProbe?.searchedStates ?? 0) + (probe.searchedStates ?? 0),
      dominanceBudget: dominanceStageBudget,
      dominanceStates: dominanceProbe?.searchedStates ?? 0,
      integratedBudget: budget,
      integratedStates: probe.searchedStates ?? 0,
      fellBack: false,
      qualityOutcome: "integrated-proven",
      telemetry: telemetry?.finish('integrated-proven') ?? null,
    }, coverContext);
  }

  // The integrated search and the sequential-threshold prover have very
  // different hard cases. A small bounded threshold pass can often finish
  // exactly after the integrated probe times out, and is cheaper than spending
  // the same extra states on the integrated tree.
  const thresholdStageBudget = budgets.threshold;
  const thresholdSeedKeys = probe?.keys?.length === size.count ? probe.keys : integratedSeedKeys;
  stageStart = telemetry?.begin();
  const thresholdProbe = thresholdStageBudget > 0 ? probeAtCount(size.count, {
    qualityFor,
    seedKeys: thresholdSeedKeys,
    stateBudget: thresholdStageBudget,
    integrated: false,
  }) : null;
  if (thresholdProbe) telemetry?.end('threshold', stageStart, thresholdProbe, thresholdSeedKeys, thresholdStageBudget);
  if (thresholdProbe?.completed
      && Number.isFinite(thresholdProbe.count)
      && thresholdProbe.count === size.count) {
    return buildCoverResult({
      ...thresholdProbe,
      searchedStates: (size.searchedStates ?? 0) + (dominanceProbe?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe.searchedStates ?? 0),
    }, {
      resolvedQualitySolver: "rust-threshold",
      qualitySearchedStates: (dominanceProbe?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe.searchedStates ?? 0),
      dominanceBudget: dominanceStageBudget,
      dominanceStates: dominanceProbe?.searchedStates ?? 0,
      integratedBudget: budget,
      integratedStates: probe?.searchedStates ?? 0,
      thresholdBudget: thresholdStageBudget,
      thresholdStates: thresholdProbe.searchedStates ?? 0,
      fellBack: false,
      qualityOutcome: "threshold-proven",
      telemetry: telemetry?.finish('threshold-proven') ?? null,
    }, coverContext);
  }

  // Release retained WASM input before allocating the refine working set.
  emitProgress?.('quality-solve');
  releaseProbes();
  const fallbackKeys = thresholdProbe?.keys?.length === size.count
    ? thresholdProbe.keys
    : thresholdSeedKeys;
  const idByKey = prepared.keyIndex ?? new Map(prepared.keys.map((key, id) => [key, id]));
  const fallbackIds = fallbackKeys.map((key) => idByKey.get(key));
  if (fallbackIds.some((id) => id === undefined)) {
    throw new Error("bounded quality search returned an unknown candidate");
  }
  stageStart = telemetry?.begin();
  const refined = refineQuality(solver, prepared, fallbackIds);
  telemetry?.end('refine', stageStart, { ...refined, keys: refined.selected.map(id => prepared.keys[id]) }, fallbackKeys);
  const fallbackDecision = 'refined-budget-exceeded';
  return buildCoverResult({
    count: size.count,
    keys: refined.selected.map((id) => prepared.keys[id]),
    qualityVector: refined.qualityVector,
    searchedStates: (size.searchedStates ?? 0) + (dominanceProbe?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe?.searchedStates ?? 0),
  }, {
    resolvedQualitySolver: "refine-2x2",
    qualityProven: false,
    qualitySearchedStates: (dominanceProbe?.searchedStates ?? 0) + (probe?.searchedStates ?? 0) + (thresholdProbe?.searchedStates ?? 0),
    dominanceBudget: dominanceStageBudget,
    dominanceStates: dominanceProbe?.searchedStates ?? 0,
    integratedBudget: budget,
    integratedStates: probe?.searchedStates ?? 0,
    thresholdBudget: thresholdStageBudget,
    thresholdStates: thresholdProbe?.searchedStates ?? 0,
    fellBack: true,
    qualityOutcome: fallbackDecision,
    qualityRefinementPasses: refined.passes,
    telemetry: telemetry?.finish(fallbackDecision) ?? null,
  }, coverContext);
}
