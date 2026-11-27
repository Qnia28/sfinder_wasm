import { coverTargets } from "./batch-cover.mjs";
import { batchReachability, boolMirror, decodedTargets } from "./batch-feature-common.mjs";
import { expandPatternCasesInternal, queuesForFinder } from "./pattern.mjs";
import { validateTargetLines } from "./pc-input.mjs";
import { calculateCoverCount } from "./batch-cover-count-feature.mjs";
export { calculateCoverCount } from "./batch-cover-count-feature.mjs";

export async function calculateCover({
  sourceFumen,
  pattern,
  clear = 4,
  mode = "normal",
  mirror = "no",
  useHold = true,
  outputMode = "variants",
  maxBatchPrefixes = 65536,
}) {
  if (outputMode === 'count') return calculateCoverCount({ sourceFumen, pattern, clear, mode, mirror, useHold, maxBatchPrefixes });
  validateTargetLines(clear);
  if (!['variants', 'coverage'].includes(outputMode)) throw new RangeError(`unsupported cover outputMode '${outputMode}'`);
  return calculateTargetCover({ sourceFumen, pattern, clear, mode, mirror, useHold, outputMode });
}

export async function calculateTargetCover({ sourceFumen, targets, pattern, clear, mode, mirror, useHold, outputMode }) {
  const finderPattern = queuesForFinder(pattern);
  const queues = expandPatternCasesInternal(finderPattern);
  targets ??= decodedTargets(sourceFumen, clear);
  const heights = [...new Set(targets.map((target) => target._batchHeight ?? clear))];
  const reachabilityByHeight = new Map();
  for (const height of heights) {
    reachabilityByHeight.set(height, await batchReachability(height, "jstris"));
  }
  const reachability = reachabilityByHeight.get(clear) ?? reachabilityByHeight.values().next().value;
  const result = coverTargets({
    targets,
    queues,
    height: clear,
    reachability,
    reachabilityForHeight: (height) => reachabilityByHeight.get(height),
    useHold,
    mirror: boolMirror(mirror),
    mode,
    coverageOnly: outputMode === "coverage",
  });
  return {
    pathPattern: finderPattern,
    analysisPattern: pattern,
    mode: result.mode,
    mirror: boolMirror(mirror),
    covered: result.covered,
    total: result.total,
    failed: result.failed.length,
    failedQueues: result.failed,
    percent: result.total ? result.covered / result.total * 100 : 0,
    targets: result.targets,
  };
}
