import { calculateLegacySaveMinimals, calculateSaveMinimals, encodeSaveMinimalFumen } from "./minimals-feature.mjs";
import { expandWorkerPatternCases, queuesForFinder } from "./pattern.mjs";
import { decodeAndValidate } from "./pc-input.mjs";
import { DEFAULT_FAST_POLICY } from './fast-budget-policy.mjs';

export function calculateLegacyMinimalsFeature({
  sourceFumen,
  pattern,
  wantedSave,
  clear = 4,
  solver,
  useHold = true,
}) {
  const context = decodeAndValidate(sourceFumen, clear);
  const calculation = calculateLegacySaveMinimals({
    sourceFumen,
    analysisPattern: pattern,
    wantedSave,
    solver,
    useHold,
    height: clear,
  }, context, expandWorkerPatternCases);
  return {
    pathPattern: queuesForFinder(pattern),
    analysisPattern: pattern,
    total: calculation.queues.length,
    saveSuccess: calculation.saveSuccess,
    minimalCount: calculation.minimalCount,
    coverageCounts: calculation.coverageCounts,
    fumen: encodeSaveMinimalFumen(calculation),
  };
}


export async function calculateMinimalsFeature({
  sourceFumen,
  pattern,
  wantedSave,
  clear = 4,
  solver,
  useHold = true,
  exactHumanQuality = undefined,
  primary = undefined, Primary = undefined,
  useHiGHS = undefined,
  UseHiGHS = undefined,
  fastStateBudget = undefined,
  fastPolicy = DEFAULT_FAST_POLICY, fastPreviewBudget = undefined, fastGraceBudget = undefined, fastDiagnostics = false,
  primaryProof = "standard",
  secondary = 'auto',
  signal = null,
}) {
  const context = decodeAndValidate(sourceFumen, clear);
  const calculation = await calculateSaveMinimals({
    sourceFumen,
    analysisPattern: pattern,
    wantedSave,
    solver,
    useHold,
    height: clear,
    exactHumanQuality,
    primary: primary ?? Primary,
    useHiGHS: useHiGHS ?? UseHiGHS ?? "auto",
    fastStateBudget,
    fastPolicy, fastPreviewBudget, fastGraceBudget, fastDiagnostics,
    primaryProof,
    secondary,
    signal,
  }, context, expandWorkerPatternCases);
  return {
    pathPattern: queuesForFinder(pattern),
    analysisPattern: pattern,
    total: calculation.queues.length,
    saveSuccess: calculation.saveSuccess,
    minimalCount: calculation.minimalCount,
    coverageCounts: calculation.coverageCounts,
    fumen: encodeSaveMinimalFumen(calculation),
    minimumCoverBackend: calculation.minimumCoverBackend,
    cardinalityBackend: calculation.cardinalityBackend,
    qualityBackend: calculation.qualityBackend,
    primaryRequested: calculation.primaryRequested,
    primaryResolved: calculation.primaryResolved,
    useHiGHSRequested: calculation.useHiGHSRequested,
    useHiGHSResolved: calculation.useHiGHSResolved,
    minimumCoverKernelCases: calculation.minimumCoverKernelCases,
    minimumCoverKernelSolutions: calculation.minimumCoverKernelSolutions,
    minimumCoverKernelEntries: calculation.minimumCoverKernelEntries,
    fastDominancePreviewBudget: calculation.fastDominancePreviewBudget,
    fastDominancePreviewStates: calculation.fastDominancePreviewStates,
    fastProbeBudget: calculation.fastProbeBudget,
    fastProbeStates: calculation.fastProbeStates,
    fastThresholdBudget: calculation.fastThresholdBudget,
    fastThresholdStates: calculation.fastThresholdStates,
    fastFallback: calculation.fastFallback,
    fastDecision: calculation.fastDecision,
    fastTelemetry: calculation.fastTelemetry,
    humanQualityExact: calculation.humanQualityExact,
  };
}

// Compatibility aliases. Production callers should use calculateMinimalsFeature();
// the explicit Legacy name is the synchronous pre-2.1 behavior.
export const calculateMinimalsFeatureAsync = calculateMinimalsFeature;
export const calculateMinimalsFeatureSync = calculateLegacyMinimalsFeature;
