import { coverTargets } from "./batch-cover.mjs";
import { mirrorOperations, normalizeCoverMode } from "./batch-orders.mjs";
import { validateMirror, decodedTargets, loadReachabilityByHeight } from "./batch-setup.mjs";
import {
  bigIntPercent,
  bigIntToNumeric,
  createPatternPrefixSource,
  validateMaxBatchPrefixes,
} from "./pattern-prefix-source.mjs";
import { expandPatternCasesInternal, normalizeFinderPattern } from "./pattern.mjs";
import { validateBooleanOption, validateClearHeight } from "./pc-input.mjs";

export async function calculateCover({
  sourceFumen,
  pattern,
  clear = 4,
  mode = "normal",
  mirror = false,
  useHold = true,
  outputMode = "variants",
  maxBatchPrefixes = 65536,
}, ready, encode) {
  if (outputMode === 'count') return calculateCoverCount({ sourceFumen, pattern, clear, mode, mirror, useHold, maxBatchPrefixes }, ready, encode);
  validateMirror(mirror);
  validateBooleanOption("useHold", useHold);
  validateClearHeight(clear);
  if (!['variants', 'coverage'].includes(outputMode)) throw new RangeError(`unsupported cover outputMode '${outputMode}'`);
  return calculateTargetCover({ sourceFumen, pattern, clear, mode, mirror, useHold, outputMode }, ready, encode);
}

export async function calculateTargetCover({ sourceFumen, targets, pattern, clear, mode, mirror, useHold, outputMode }, ready, encode) {
  mirror = validateMirror(mirror);
  const finderPattern = normalizeFinderPattern(pattern);
  const queues = expandPatternCasesInternal(finderPattern);
  targets ??= decodedTargets(sourceFumen, clear);
  const { reachability, reachabilityByHeight } = await loadReachabilityByHeight(targets, clear, "jstris");
  ready?.();
  const result = coverTargets({
    targets,
    queues,
    height: clear,
    reachability,
    reachabilityForHeight: (height) => reachabilityByHeight.get(height),
    useHold,
    mirror,
    mode,
    coverageOnly: outputMode === "coverage",
  });
  encode?.();
  return {
    normalizedPattern: finderPattern,
    pattern,
    mode: result.mode,
    mirror,
    covered: result.covered,
    total: result.total,
    failed: result.failed.length,
    failedQueues: result.failed,
    percent: result.total ? result.covered / result.total * 100 : 0,
    targets: result.targets,
  };
}

// Count is a separate output contract: exact weighted prefixes, no concrete
// covered/failed queue lists and no variants/orders. Target union is evaluated
// BEFORE multiplying by suffix weights (including duplicate branch weights).
export async function calculateCoverCount({
  sourceFumen, pattern, clear = 4, mode = 'normal', mirror = false,
  useHold = true, maxBatchPrefixes = 65536,
}, ready, encode) {
  validateMirror(mirror);
  validateBooleanOption("useHold", useHold);
  validateClearHeight(clear);
  validateMaxBatchPrefixes(maxBatchPrefixes);
  mode = normalizeCoverMode(mode);
  const targets = decodedTargets(sourceFumen, clear);
  return calculateTargetCoverCount({ targets, pattern, clear, mode, mirror, useHold, maxBatchPrefixes }, ready, encode);
}

export async function calculateTargetCoverCount({ targets, pattern, clear = 4, mode = 'normal', mirror = false, useHold = true, maxBatchPrefixes = 65536 }, ready, encode) {
  validateClearHeight(clear);
  validateMaxBatchPrefixes(maxBatchPrefixes);
  mode = normalizeCoverMode(mode);
  mirror = validateMirror(mirror);
  const finderPattern = normalizeFinderPattern(pattern);
  const take = targets.reduce((max, t) => Math.max(max, t.operations.length), 0) + (useHold ? 1 : 0);
  const source = createPatternPrefixSource(finderPattern, take);
  const { reachability, reachabilityByHeight } = await loadReachabilityByHeight(targets, clear, 'jstris');
  ready?.();
  const totals = targets.flatMap(target => {
    const { _batchHeight, variants, orders, ...metadata } = target;
    const rows = [{ ...metadata, mirror: false, mode, coverage: 0n }];
    if (mirror) rows.push({ ...metadata, ...mirrorOperations(target.base, target.operations, _batchHeight ?? clear), mirror: true, mode, coverage: 0n });
    return rows;
  });
  let covered = 0n;
  let evaluatedPrefixes = 0;
  const batch = new Map();
  function flush() {
    if (!batch.size) return;
    const queues = [...batch.keys()];
    const result = coverTargets({
      targets, queues, height: clear, reachability,
      reachabilityForHeight: h => reachabilityByHeight.get(h),
      useHold, mirror, mode, coverageOnly: true,
    });
    const failed = new Set(result.failed);
    for (const queue of queues) if (!failed.has(queue)) covered += batch.get(queue);
    for (let i = 0; i < result.targets.length; i++) {
      for (const queue of result.targets[i].covered) totals[i].coverage += batch.get(queue);
    }
    evaluatedPrefixes += queues.length;
    batch.clear();
  }
  for (const { queue, weight } of source.prefixes()) {
    batch.set(queue, (batch.get(queue) ?? 0n) + weight);
    if (batch.size >= maxBatchPrefixes) flush();
  }
  flush();
  const total = source.total, failed = total - covered;
  encode?.();
  return {
    outputMode: 'count', normalizedPattern: finderPattern, pattern, mode, mirror,
    total: bigIntToNumeric(total), covered: bigIntToNumeric(covered), failed: bigIntToNumeric(failed),
    totalExact: total.toString(), coveredExact: covered.toString(), failedExact: failed.toString(),
    percent: bigIntPercent(covered, total),
    evaluatedPrefixes,
    targets: totals.map(t => ({ ...t, coverage: bigIntToNumeric(t.coverage), coverageExact: t.coverage.toString() })),
  };
}
