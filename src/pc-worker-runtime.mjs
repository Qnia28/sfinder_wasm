import { calculateChance } from "./chance-feature.mjs";
import { calculateMinimalsFeature } from "./minimals-feature.mjs";
import { calculatePathFeature } from "./path-feature.mjs";
import { calculatePerSaveMinimalsFeature } from "./per-save-minimals-feature.mjs";
import { calculateSaves } from "./saves-feature.mjs";
import { solveSingleQueueFeature } from "./pc-solve.mjs";
import { resetPcSolvers, solverByHeight } from "./pc-solver-cache.mjs";
import { UnsupportedClearHeightError, validateBooleanOption, validateClearHeight } from "./pc-input.mjs";
import { PC_INPUT_KEYS, validateWorkerInput } from "./worker-input.mjs";

export function getPcSolver(height) {
  try {
    if (height === undefined) throw new UnsupportedClearHeightError(height);
    validateClearHeight(height);
  } catch (error) {
    return Promise.reject(error);
  }
  return solverByHeight(height);
}

const removedKinds = new Map([
  ['legacy-minimals', "request kind 'legacy-minimals' was removed in 4.0; use 'minimals'"],
  ['fourth', "request kind 'fourth' was removed in 4.0"],
  ['fifth', "request kind 'fifth' was removed in 4.0"],
]);

const legacyOptions = [
  ['targetLines', "option 'targetLines' was renamed in 4.0; use 'clear'"],
  ['primary', "option 'primary' was renamed in 4.0; use 'sizeSolver'"],
  ['Primary', "option 'Primary' was renamed in 4.0; use 'sizeSolver'"],
  ['useHiGHS', "option 'useHiGHS' was removed in 4.0; use 'sizeSolver' ('auto' | 'rust' | 'highs' | 'cpsat')"],
  ['UseHiGHS', "option 'UseHiGHS' was removed in 4.0; use 'sizeSolver' ('auto' | 'rust' | 'highs' | 'cpsat')"],
  ['secondary', "option 'secondary' was replaced in 4.0; use 'quality' ('bounded' | 'optimal' | 'refine') and 'qualitySolver'"],
  ['exactHumanQuality', "option 'exactHumanQuality' was removed in 4.0; use 'quality' ('bounded' | 'optimal' | 'refine')"],
  ['filterWorkers', "option 'filterWorkers' was removed in 4.0; use 'qualityWorkers'"],
  ['secondaryWorkers', "option 'secondaryWorkers' was renamed in 4.0; use 'qualityWorkers'"],
  ['fastPolicy', "option 'fastPolicy' was replaced in 4.0; use 'qualityTuning'"],
  ['fastStateBudget', "option 'fastStateBudget' was renamed in 4.0; use 'qualityTuning.integratedBudget'"],
  ['fastPreviewBudget', "option 'fastPreviewBudget' was renamed in 4.0; use 'qualityTuning.dominanceBudget'"],
  ['fastGraceBudget', "option 'fastGraceBudget' was renamed in 4.0; use 'qualityTuning.thresholdBudget'"],
  ['fastDiagnostics', "option 'fastDiagnostics' was replaced in 4.0; use 'telemetry' (false | 'timing' | 'trace')"],
  ['secondaryTriage', "option 'secondaryTriage' was replaced in 4.0; use 'qualityTuning'"],
  ['secondaryProbeBudget', "option 'secondaryProbeBudget' was renamed in 4.0; use 'qualityTuning.probeBudget'"],
  ['secondaryDiagnostics', "option 'secondaryDiagnostics' was replaced in 4.0; use 'telemetry' (false | 'timing' | 'trace')"],
  ['singleSaveMask', "option 'singleSaveMask' was removed in 4.0; compact save masks are selected automatically"],
  ['outcomeCache', "option 'outcomeCache' was removed in 4.0"],
  ['primaryProof', "option 'primaryProof' was removed in 4.0"],
  ['secondaryCpDelayMs', "option 'secondaryCpDelayMs' was removed in 4.0"],
  ['candidateLimit', "option 'candidateLimit' was removed in 4.0; single-queue search is always exact"],
];

function rejectLegacyPcRequest({ kind, input }) {
  if (removedKinds.has(kind)) throw new RangeError(removedKinds.get(kind));
  if (!input) return;
  for (const [key, message] of legacyOptions) {
    if (input[key] !== undefined) throw new RangeError(message);
  }
}

export async function runPcWorkerRequest(request, emitProgress = null) {
  rejectLegacyPcRequest(request);
  validateWorkerInput(PC_INPUT_KEYS, request.kind, request.input);
  validateBooleanOption("useHold", request.input.useHold);
  const clear = validateClearHeight(request.input.clear ?? 4);
  try {
    const solver = await solverByHeight(clear);
    emitProgress?.('ready', { clear });
    const input = { ...request.input, solver, emitProgress };
    emitProgress?.('enumerate');
    switch (request.kind) {
      case "path": return calculatePathFeature(input);
      case "chance": return calculateChance(input);
      case "saves": return calculateSaves(input);
      case "minimals": return await calculateMinimalsFeature(input);
      case "per-save-minimals": return await calculatePerSaveMinimalsFeature(input);
      case "solve-one":
      case "solve-all":
      case "per-save-all": return solveSingleQueueFeature(request.kind, input);
    }
  } catch (error) {
    if (error instanceof WebAssembly.RuntimeError) resetPcSolvers();
    throw error;
  }
}
