import { boardFromFumenPage } from "./board.mjs";
import { combineWithIntro, solutionPage } from "./fumen.mjs";
import { extractCoverOptions } from "./cover-policy.mjs";
import { expandPatternCasesInternal } from "./pattern.mjs";
import { decodeAndValidate, decodeSourceFumen, pcCellCounts, validateBooleanOption, validateClearHeight } from "./pc-input.mjs";
import { calculatePerSaveMinimalsFromBoardAsync } from "./per-save-minimals-core.mjs";

export class PerSaveMinimalsInputError extends Error {
  constructor(message) {
    super(message);
    this.name = 'PerSaveMinimalsInputError';
  }
}

export async function calculatePerSaveMinimalsFeature(input) {
  const {
    sourceFumen,
    pattern,
    title = "",
    clear = 4,
    solver,
    useHold = true,
    qualityWorkers = 'auto',
  } = input;
  const context = decodeAndValidate(sourceFumen, clear);
  const calculation = await calculatePerSaveMinimalsAsync({
    sizeSolver: input.sizeSolver,
    quality: input.quality,
    qualitySolver: input.qualitySolver,
    qualityTuning: input.qualityTuning,
    telemetry: input.telemetry,
    signal: input.signal,
    emitProgress: input.emitProgress,
    sourceFumen,
    pattern,
    solver,
    useHold,
    clear,
    includeCoverage: false,
    qualityWorkers,
  }, context);
  input.emitProgress?.('encode');
  const encoded = encodePerSaveMinimals({ sourceFumen, title, calculation }, context.page);
  const results = {};
  for (const [piece, result] of Object.entries(calculation.results)) {
    results[piece] = {
      piece: result.piece,
      success: result.success,
      pcSuccess: result.pcSuccess,
      total: result.total,
      saveRate: result.saveRate,
      guaranteed: result.guaranteed,
      minimalCount: result.minimalCount,
      coverageCounts: result.coverageCounts,
      playableOrderCount: result.playableOrderCount,
      label: result.label,
      qualityProven: result.qualityProven,
      diagnostics: result.diagnostics,
    };
  }
  return {
    clear: calculation.clear,
    occupiedCells: calculation.occupiedCells,
    remainingCells: calculation.remainingCells,
    piecesNeeded: calculation.piecesNeeded,
    expectedQueueLength: calculation.expectedQueueLength,
    total: calculation.total,
    pcSuccess: calculation.pcSuccess,
    pcRate: calculation.pcRate,
    results,
    pageCounts: encoded.pageCounts,
    fumen: encoded.fumen,
  };
}

export async function calculatePerSaveMinimalsAsync(input, context) {
  const {
    sourceFumen, pattern, solver, useHold = true, clear = 4,
    smallExactMaxCandidates = 48, includeCoverage = true, qualityWorkers = 'auto',
  } = input;
  validateBooleanOption("useHold", useHold);
  const coverOptions = extractCoverOptions(input);
  if (!context) validateClearHeight(clear);
  const geometry = perSaveInputGeometry({ sourceFumen, clear }, context);
  const queues = expandPatternCasesInternal(pattern);
  if (queues.length === 0) throw new PerSaveMinimalsInputError('pattern expands to no queues');
  const badQueue = queues.find(entry => entry.queue.length !== geometry.expectedQueueLength);
  if (badQueue) {
    throw new PerSaveMinimalsInputError(
      `queue length is incompatible with this board: expected ${geometry.expectedQueueLength} ` +
      `(${geometry.piecesNeeded} pieces needed + 1 save), got ${badQueue.queue.length}`,
    );
  }
  return {
    ...await calculatePerSaveMinimalsFromBoardAsync({
      board: geometry.board, queues, solver, useHold,
      ...coverOptions,
      emitProgress: input.emitProgress && firstPiecePhase(input.emitProgress),
      smallExactMaxCandidates, includeCoverage, qualityWorkers,
    }),
    clear,
    occupiedCells: geometry.occupiedCells,
    remainingCells: geometry.remainingCells,
    piecesNeeded: geometry.piecesNeeded,
    expectedQueueLength: geometry.expectedQueueLength,
  };
}

// Pieces can run different quality routes; report each phase once per request.
function firstPiecePhase(emit) {
  const seen = new Set();
  return phase => {
    if (seen.has(phase)) return;
    seen.add(phase);
    emit(phase);
  };
}

export function perSaveInputGeometry({ sourceFumen, clear }, context) {
  const page = context?.page ?? decodeSourceFumen(sourceFumen)[0];
  const board = context?.board ?? boardFromFumenPage(page, clear);
  const { occupiedCells, remainingCells, piecesNeeded } = pcCellCounts(board, clear);
  if (remainingCells <= 0) {
    throw new PerSaveMinimalsInputError(
      `per-save minimals requires unfilled target cells: clear=${clear}, occupiedCells=${occupiedCells}`,
    );
  }
  if (remainingCells % 4 !== 0) {
    throw new PerSaveMinimalsInputError(
      `occupied cell count is incompatible with a ${clear}-line PC: ` +
      `remainingCells=${remainingCells} is not divisible by 4`,
    );
  }
  const expectedQueueLength = piecesNeeded + 1;
  return { page, board, occupiedCells, remainingCells, piecesNeeded, expectedQueueLength };
}

export function encodePerSaveMinimals({ sourceFumen, title = '', calculation }, sourcePage) {
  const pages = [];
  const pageCounts = {};
  for (const piece of Object.keys(calculation.results)) {
    const result = calculation.results[piece];
    pageCounts[piece] = result.solutions.length;
    for (const solution of result.solutions) {
      pages.push(solutionPage(calculation.board, solution, result.label, calculation.clear));
    }
  }
  return { fumen: combineWithIntro(sourceFumen, title, pages, sourcePage), pageCounts };
}
