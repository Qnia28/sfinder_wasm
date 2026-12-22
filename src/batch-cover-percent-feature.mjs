import { countChancePrefixes } from './chance-feature.mjs';
import { encoder } from "./vendor/tetris-fumen/index.mjs";
import { calculateTargetCover, calculateTargetCoverCount } from "./batch-cover-feature.mjs";
import { coverPercentTargets } from "./batch-cover-percent-targets.mjs";
import { boardMask, MAX_HEIGHT } from "./board.mjs";
import { decodeSourceFumen, validateBooleanOption, validateClearHeight, validatePcBoardAndPatternDepth } from "./pc-input.mjs";
import { pcSolver, solutionFromOps, validateMirror } from "./batch-setup.mjs";
import { solutionPage } from "./fumen.mjs";
import { solveQueuesExistence } from "./pc-enumeration-engine.mjs";
import { expandPattern, parsePattern } from "./pattern.mjs";
import { bigIntPercent } from "./pattern-prefix-source.mjs";

export async function calculateCoverPercent({
  sourceFumen,
  pattern,
  coverPattern,
  percentPattern,
  clear = 4,
  mode = "normal",
  mirror = false,
  useHold = true,
  outputMode = "queues",
  maxBatchPrefixes = 65536,
}, loadWorkerSolver, ready, encode) {
  validateMirror(mirror);
  validateBooleanOption("useHold", useHold);
  if (!["queues","count"].includes(outputMode)) throw new RangeError(`unsupported cover-percent outputMode '${outputMode}'`);
  const countOnly = outputMode === "count";
  const coverInput = coverPattern ?? pattern;
  const percentInput = percentPattern ?? pattern;
  if (!coverInput || !percentInput) throw new Error("cover and percent patterns are required");

  validateClearHeight(clear);
  const targets = coverPercentTargets(decodeSourceFumen(sourceFumen), clear);
  const coverArgs = { targets, pattern: coverInput, clear, mode, mirror, useHold, maxBatchPrefixes };
  const cover = countOnly ? await calculateTargetCoverCount(coverArgs, ready)
    : await calculateTargetCover({ ...coverArgs, outputMode: 'coverage' }, ready);
  const percentQueues = countOnly ? null : expandPattern(percentInput);
  const percentDepth = percentQueues?.[0]?.length ?? parsePattern(percentInput).depth;
  const solver = await (loadWorkerSolver ? loadWorkerSolver() : pcSolver(clear));
  try {
    const byDrawing = new Map();
    const solveCache = new Map();
    for (const target of cover.targets) {
      // Java percent reads only the bottom `clear` rows of the assembled gray drawing.
      const occupied = (target.base | target.operations.reduce((mask, operation) => mask | operation.mask, 0n)) & boardMask(clear);
      const cacheKey = occupied.toString(16);
      let solve = solveCache.get(cacheKey);
      if (solve === undefined) {
        const piecesNeeded = validatePcBoardAndPatternDepth(occupied, clear, percentDepth, { allowFilled: true });
        solve = countOnly
          ? countChancePrefixes({ board: occupied, pattern: percentInput, piecesNeeded, solver, useHold, maxBatchPrefixes })
          : solvePercentQueues({ occupied, piecesNeeded, percentQueues, percentDepth, solver, useHold });
        solveCache.set(cacheKey, solve);
      }
      const solution = solutionFromOps(target.operations);
      byDrawing.set(`${target.base}:${solution.key}`, {
        solution,
        base: target.base,
        mirror: !!target.mirror,
        covered: target.coverage,
        coverPercent: countOnly ? bigIntPercent(BigInt(target.coverageExact), BigInt(cover.totalExact)) : cover.total ? target.coverage / cover.total * 100 : 0,
        solve: countOnly ? solve.success : solve,
        solveTotal: countOnly ? solve.total : percentQueues.length,
        solvePercent: countOnly ? solve.percent : percentQueues.length ? solve / percentQueues.length * 100 : 0,
        ...(countOnly ? {coveredExact:target.coverageExact,solveExact:solve.successExact,solveTotalExact:solve.totalExact} : {}),
      });
    }
    const rows = [...byDrawing.values()];
    // The wrapper ranks Java's two-decimal Solve rates; equal rates keep input order.
    rows.sort((left, right) => Math.round(right.solvePercent * 100) - Math.round(left.solvePercent * 100));
    encode?.();
    const fumen = encoder.encode(rows.map((row) => solutionPage(
      row.base,
      row.solution,
      `Cover: ${Number(row.coverPercent.toFixed(2))}, Solve: ${Number(row.solvePercent.toFixed(2))}`,
      MAX_HEIGHT,
    )));
    return {
      ...(countOnly ? {outputMode,totalExact:cover.totalExact,coveredExact:cover.coveredExact,failedExact:cover.failedExact} : {}),
      coverPattern: coverInput,
      normalizedCoverPattern: cover.normalizedPattern,
      percentPattern: percentInput,
      covered: cover.covered,
      total: cover.total,
      failed: cover.failed,
      totalCoverPercent: cover.percent,
      solutions: rows,
      solutionCount: rows.length,
      fumen,
    };
  } finally {
    if (!loadWorkerSolver) solver.close();
  }
}

function solvePercentQueues({ occupied, piecesNeeded, percentQueues, percentDepth, solver, useHold }) {
  const take = piecesNeeded + (useHold ? 1 : 0);
  if (percentDepth <= take) {
    return solveQueuesExistence({
      board: occupied,
      queues: percentQueues,
      solver,
      useHold,
    }).reduce((count, possible) => count + (possible ? 1 : 0), 0);
  }
  const weightsByPrefix = new Map();
  for (const queue of percentQueues) {
    const prefix = queue.length > take ? queue.slice(0, take) : queue;
    weightsByPrefix.set(prefix, (weightsByPrefix.get(prefix) ?? 0) + 1);
  }
  const prefixes = [...weightsByPrefix.keys()];
  const solved = solveQueuesExistence({ board: occupied, queues: prefixes, solver, useHold });
  let count = 0;
  for (let i = 0; i < prefixes.length; i += 1) {
    if (solved[i]) count += weightsByPrefix.get(prefixes[i]);
  }
  return count;
}
