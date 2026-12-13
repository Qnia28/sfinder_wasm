import { boardFromFumenPage } from "./board.mjs";
import { encodePages } from "./fumen.mjs";
import { decodeAndValidate, decodeSourceFumen, withBoardPatternLimitHint } from "./pc-input.mjs";
import { expandPatternCases, expandWorkerPatternCases, normalizeFinderPattern } from "./pattern.mjs";
import { mapQueuesCached } from "./pc-enumeration-engine.mjs";
import { PC_ROUTING_PROFILES, shouldUsePatternBackend } from "./pc-routing-policy.mjs";
import { compareStableKeys } from "./pc-wasm-abi.mjs";

export const PATH_FOUR_LINE_PATTERN_MIN_CASES = PC_ROUTING_PROFILES.path.fourLinePatternMinCases;
export const PATH_TALL_PATTERN_MIN_CASES = PC_ROUTING_PROFILES.path.tallPatternMinCases;

export function calculatePathFeature({
  sourceFumen,
  pattern,
  clear = 4,
  solver,
  useHold = true,
  emitProgress,
}) {
  const { board } = decodeAndValidate(sourceFumen, clear);
  const calculation = withBoardPatternLimitHint(pattern, { board, clear, useHold }, () =>
    calculatePath({ sourceFumen, pattern, solver, useHold, height: clear, board }, expandWorkerPatternCases));
  emitProgress?.('encode');
  return {
    normalizedPattern: normalizeFinderPattern(pattern),
    pattern,
    total: calculation.total,
    solutionCount: calculation.solutions.length,
    coverageCounts: calculation.coverageCounts,
    enumerationBackend: calculation.enumerationBackend,
    fumen: encodePathFumen(calculation),
  };
}

export function calculatePath({
  sourceFumen,
  pattern,
  solver,
  useHold = true,
  height = 4,
  board = null,
  fourLinePatternMinCases = PATH_FOUR_LINE_PATTERN_MIN_CASES,
  tallPatternMinCases = PATH_TALL_PATTERN_MIN_CASES,
}, expandCases = expandPatternCases) {
  const initialBoard = board ?? boardFromFumenPage(decodeSourceFumen(sourceFumen)[0], height);
  const cases = expandCases(pattern);
  const queues = cases.map((entry) => entry.queue);
  const usePattern = shouldUsePatternBackend({
    profile: "path",
    height: solver.height,
    caseCount: cases.length,
    available: typeof solver.enumeratePcPath === "function",
    fourLinePatternMinCases,
    tallPatternMinCases,
  });
  const packed = usePattern ? solver.enumeratePcPath(initialBoard, queues, useHold) : null;
  const scalarMethod = typeof solver.enumeratePcGeometry === "function" ? "enumeratePcGeometry" : "enumeratePc";
  const ordered = packed
    ? collectCompactPatternPath(packed)
    : collectScalarPath(mapQueuesCached(queues, (queue) => solver[scalarMethod](initialBoard, queue, useHold)));

  return {
    board: initialBoard,
    height,
    cases,
    total: cases.length,
    enumerationBackend: packed ? "pattern" : "scalar",
    solutions: ordered.map((entry) => entry.solution),
    coverageCounts: ordered.map((entry) => entry.coverageCount),
  };
}

export function encodePathFumen(calculation) {
  if (calculation.solutions.length === 0) return null;
  const total = calculation.total;
  const comments = calculation.coverageCounts.map((count) =>
    `${(count / total * 100).toFixed(2)}% (${count}/${total})`);
  return encodePages(
    calculation.board,
    calculation.solutions,
    comments,
    calculation.height ?? 4,
  );
}

function geometryOf(solution) {
  return { masks: solution.masks, key: solution.key };
}

function compareCoverageRows(left, right) {
  return right.coverageCount - left.coverageCount
    || compareStableKeys(left.solution.key, right.solution.key);
}

function collectCompactPatternPath(packed) {
  const ordered = packed.solutions.map((solution, index) => ({
    solution,
    coverageCount: packed.coverageCounts[index],
  }));
  ordered.sort(compareCoverageRows);
  return ordered;
}

function collectScalarPath(rows) {
  const byKey = new Map();

  for (const solutions of rows) {
    for (const solution of solutions) {
      const current = byKey.get(solution.key);
      if (current) current.coverageCount += 1;
      else byKey.set(solution.key, { solution: geometryOf(solution), coverageCount: 1 });
    }
  }

  const ordered = [...byKey.values()];
  ordered.sort(compareCoverageRows);
  return ordered;
}
