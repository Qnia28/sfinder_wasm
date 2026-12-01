import { calculateChanceCountFromBoard } from './chance-feature.mjs';
import { decoder, encoder } from "tetris-fumen";
import { calculateTargetCover } from "./batch-cover-feature.mjs";
import { calculateTargetCoverCount } from "./batch-cover-count-feature.mjs";
import { coverPercentTargets } from "./cover-percent-targets.mjs";
import { boardMask, MAX_HEIGHT, popcount } from "./board.mjs";
import { validateTargetLines } from "./pc-input.mjs";
import { pcSolver, solutionFromOps } from "./batch-feature-common.mjs";
import { solutionPage } from "./fumen.mjs";
import { solveQueuesExistence } from "./pc-enumeration-engine.mjs";
import { expandPattern, parsePattern } from "./pattern.mjs";

export async function calculateCoverPercent({
  sourceFumen,
  pattern,
  coverPattern,
  percentPattern,
  clear = 4,
  mode = "normal",
  mirror = "no",
  useHold = true,
  outputMode = "queues",
  maxBatchPrefixes = 65536,
}, loadWorkerSolver) {
  if (!["queues","count"].includes(outputMode)) throw new RangeError(`unsupported cover-percent outputMode '${outputMode}'`);
  const countOnly = outputMode === "count";
  const coverInput = coverPattern ?? pattern;
  const percentInput = percentPattern ?? pattern;
  if (!coverInput || !percentInput) throw new Error("cover and percent patterns are required");

  validateTargetLines(clear);
  const targets = coverPercentTargets(decoder.decode(sourceFumen), clear);
  const coverArgs = { targets, pattern: coverInput, clear, mode, mirror, useHold, maxBatchPrefixes };
  const cover = countOnly ? await calculateTargetCoverCount(coverArgs)
    : await calculateTargetCover({ ...coverArgs, outputMode: 'coverage' });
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
        validatePercentDepth(occupied, clear, percentDepth);
        solve = countOnly ? calculateChanceCountFromBoard({board:occupied,pattern:percentInput,clear,solver,useHold,maxBatchPrefixes}) : solveQueuesExistence({
          board: occupied,
          queues: percentQueues,
          solver,
          useHold,
        }).reduce((count, possible) => count + (possible ? 1 : 0), 0);
        solveCache.set(cacheKey, solve);
      }
      const solution = solutionFromOps(target.operations);
      byDrawing.set(`${target.base}:${solution.key}`, {
        solution,
        base: target.base,
        mirror: !!target.mirror,
        covered: target.coverage,
        coverPercent: countOnly ? (BigInt(cover.totalExact) ? Number(BigInt(target.coverageExact)*100000000000000n/BigInt(cover.totalExact))/1000000000000 : 0) : cover.total ? target.coverage / cover.total * 100 : 0,
        solve: countOnly ? solve.success : solve,
        solveTotal: countOnly ? solve.total : percentQueues.length,
        solvePercent: countOnly ? solve.percent : percentQueues.length ? solve / percentQueues.length * 100 : 0,
        ...(countOnly ? {coveredExact:target.coverageExact,solveExact:solve.successExact,solveTotalExact:solve.totalExact} : {}),
      });
    }
    const rows = [...byDrawing.values()];
    // The wrapper ranks Java's two-decimal Solve rates; equal rates keep input order.
    rows.sort((left, right) => Math.round(right.solvePercent * 100) - Math.round(left.solvePercent * 100));
    const fumen = encoder.encode(rows.map((row) => solutionPage(
      row.base,
      row.solution,
      `Cover: ${Number(row.coverPercent.toFixed(2))}, Solve: ${Number(row.solvePercent.toFixed(2))}`,
      MAX_HEIGHT,
    )));
    return {
      ...(countOnly ? {outputMode,totalExact:cover.totalExact,coveredExact:cover.coveredExact,failedExact:cover.failedExact} : {}),
      coverPattern: cover.pathPattern,
      percentPattern: percentInput,
      covered: cover.covered,
      total: cover.total,
      failed: cover.failed,
      totalCoverPercent: cover.percent,
      solutions: rows,
      count: rows.length,
      fumen,
    };
  } finally {
    if (!loadWorkerSolver) solver.close();
  }
}

function validatePercentDepth(occupied, clear, depth) {
  const empty = clear * 10 - popcount(occupied);
  if (empty % 4) throw new RangeError(`Empty block in field should be multiples of 4: EmptyCount=${empty}`);
  if (depth < empty / 4) throw new RangeError(`Should specify equal to or more than ${empty / 4} pieces: CurrentPieces=${depth}`);
}
