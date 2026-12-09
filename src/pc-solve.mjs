import { combineWithIntro, solutionPage } from "./fumen.mjs";
import { exactQueue, pcGeometry } from "./pc-input.mjs";
import { pieceFromRustCode, requirePositiveQuality, compareStableKeys } from "./pc-wasm-abi.mjs";
import { PER_SAVE_DISPLAY_ORDER, unusedPieceForSolution } from "./saves.mjs";

function sortedSolutions(solutions) {
  return [...solutions].sort((left, right) => compareStableKeys(left.key, right.key));
}

function prepareSingleQueueInput({ sourceFumen, pattern, clear }, extraPieces, label) {
  const current = pcGeometry(sourceFumen, clear);
  const queue = exactQueue(pattern, current.piecesNeeded + extraPieces, label);
  return { current, queue };
}

function selectedSavedPiece(queue, solution) {
  const saved = Number(solution?.saved ?? 7);
  return pieceFromRustCode(saved) ?? unusedPieceForSolution(queue, solution);
}

export function solveOnePc({
  sourceFumen,
  pattern,
  clear = 4,
  title = "",
  solver,
  useHold = true,
  emitProgress,
}) {
  const { current, queue } = prepareSingleQueueInput(
    { sourceFumen, pattern, clear }, 0, "solve-one",
  );
  const solution = solver.bestPc(current.board, queue, useHold);
  if (!solution) {
    return {
      clear,
      occupiedCells: current.occupiedCells,
      remainingCells: current.remainingCells,
      piecesNeeded: current.piecesNeeded,
      solutionCount: 0,
      solutionKey: null,
      playableOrderCount: 0,
      fumen: null,
    };
  }
  emitProgress?.('encode');
  const page = solutionPage(current.board, solution, "Solution", clear);
  return {
    clear,
    occupiedCells: current.occupiedCells,
    remainingCells: current.remainingCells,
    piecesNeeded: current.piecesNeeded,
    solutionCount: 1,
    solutionKey: solution.key,
    playableOrderCount: requirePositiveQuality(solution.orderCount, {
      key: solution.key,
      label: "playableOrderCount",
    }),
    fumen: combineWithIntro(sourceFumen, title, [page], current.page),
  };
}

export function solveAllPc({
  sourceFumen,
  pattern,
  clear = 4,
  title = "",
  solver,
  useHold = true,
  emitProgress,
}) {
  const { current, queue } = prepareSingleQueueInput(
    { sourceFumen, pattern, clear }, 0, "solve-all",
  );
  const solutions = sortedSolutions(typeof solver.enumeratePcGeometry === 'function'
    ? solver.enumeratePcGeometry(current.board, queue, useHold)
    : solver.enumeratePc(current.board, queue, useHold));
  emitProgress?.('encode');
  const pages = solutions.map((solution, index) =>
    solutionPage(current.board, solution, `Solution ${index + 1}`, clear));
  return {
    clear,
    occupiedCells: current.occupiedCells,
    remainingCells: current.remainingCells,
    piecesNeeded: current.piecesNeeded,
    solutionCount: solutions.length,
    fumen: pages.length > 0 ? combineWithIntro(sourceFumen, title, pages, current.page) : null,
  };
}

export function solvePerSaveAllPc({
  sourceFumen,
  pattern,
  clear = 4,
  title = "",
  solver,
  useHold = true,
  emitProgress,
}) {
  const { current, queue } = prepareSingleQueueInput(
    { sourceFumen, pattern, clear }, 1, "per-save-all",
  );
  const expectedQueueLength = current.piecesNeeded + 1;
  const solutions = sortedSolutions(typeof solver.enumeratePcGeometry === 'function'
    ? solver.enumeratePcGeometry(current.board, queue, useHold)
    : solver.enumeratePc(current.board, queue, useHold));
  const grouped = new Map([...PER_SAVE_DISPLAY_ORDER].map((piece) => [piece, []]));
  for (const solution of solutions) grouped.get(selectedSavedPiece(queue, solution)).push(solution);

  emitProgress?.('encode');
  const pageCounts = {};
  const pages = [];
  for (const piece of PER_SAVE_DISPLAY_ORDER) {
    const savedSolutions = grouped.get(piece);
    pageCounts[piece] = savedSolutions.length;
    for (const solution of savedSolutions) {
      pages.push(solutionPage(current.board, solution, `Save ${piece}`, clear));
    }
  }
  return {
    clear,
    occupiedCells: current.occupiedCells,
    remainingCells: current.remainingCells,
    piecesNeeded: current.piecesNeeded,
    expectedQueueLength,
    solutionCount: solutions.length,
    pageCounts,
    fumen: pages.length > 0 ? combineWithIntro(sourceFumen, title, pages, current.page) : null,
  };
}

export function solveSingleQueueFeature(kind, input) {
  if (kind === "solve-one") return solveOnePc(input);
  if (kind === "solve-all") return solveAllPc(input);
  if (kind === "per-save-all") return solvePerSaveAllPc(input);
  throw new Error(`unknown single-queue solve kind ${kind}`);
}
