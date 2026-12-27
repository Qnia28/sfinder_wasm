import { encodePages } from "./fumen.mjs";
import { decodeAndValidate, validateBooleanOption, withPcPattern } from "./pc-input.mjs";
import { expandPattern, expandPatternCases, normalizeFinderPattern } from "./pattern.mjs";
import { expandWeightedPrefixes } from "./pattern-prefix-source.mjs";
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
  validateBooleanOption("useHold", useHold);
  const { queues, weight } = withPcPattern(pattern, { board, clear, useHold }, (piecesNeeded, depth) => {
    const take = piecesNeeded + (useHold ? 1 : 0);
    return depth > take ? expandWeightedPrefixes(pattern, take) : { queues: expandPattern(pattern), weight: 1 };
  });
  const calculation = calculatePathFromQueues({ board, height: clear, queues, solver, useHold });
  calculation.total *= weight;
  calculation.coverageCounts = calculation.coverageCounts.map(count => count * weight);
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
  fourLinePatternMinCases,
  tallPatternMinCases,
}, expandCases = expandPatternCases) {
  validateBooleanOption("useHold", useHold);
  const initialBoard = board ?? decodeAndValidate(sourceFumen, height).board;
  const cases = withPcPattern(pattern, { board: initialBoard, clear: height, useHold }, () => expandCases(pattern));
  const queues = cases.map((entry) => entry.queue);
  return calculatePathFromQueues({
    board: initialBoard, height, queues, cases, solver, useHold, fourLinePatternMinCases, tallPatternMinCases,
  });
}

function calculatePathFromQueues({
  board, height, queues, cases, solver, useHold,
  fourLinePatternMinCases = PATH_FOUR_LINE_PATTERN_MIN_CASES,
  tallPatternMinCases = PATH_TALL_PATTERN_MIN_CASES,
}) {
  const usePattern = shouldUsePatternBackend({
    profile: "path",
    height: solver.height,
    caseCount: queues.length,
    fourLinePatternMinCases,
    tallPatternMinCases,
  });
  const ordered = usePattern
    ? collectCompactPatternPath(solver.enumeratePcPath(board, queues, useHold))
    : collectScalarPath(mapQueuesCached(queues, (queue) => solver.enumeratePcGeometry(board, queue, useHold)));

  return {
    board,
    height,
    cases,
    total: queues.length,
    enumerationBackend: usePattern ? "pattern" : "scalar",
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
