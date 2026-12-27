import { createChanceSearch, solveQueuesExistence } from "./pc-enumeration-engine.mjs";
import { MAX_PATTERN_CASES, PatternExpansionError, parsePattern, expandPattern } from "./pattern.mjs";
import { decodeAndValidate, validateBooleanOption, validatePcBoardAndPatternDepth, withPcPattern } from "./pc-input.mjs";
import {
  bigIntPercent,
  bigIntToNumeric,
  createPatternPrefixSource,
  validateMaxBatchPrefixes,
} from "./pattern-prefix-source.mjs";

export function calculateChance(input) {
  const { outputMode = 'queues' } = input;
  if (outputMode === 'count') return calculateChanceCount(input);
  if (outputMode !== 'queues') throw new RangeError(`unsupported chance outputMode '${outputMode}'`);
  const { sourceFumen, pattern, clear = 4, solver, useHold = true } = input;
  validateBooleanOption("useHold", useHold);
  const { board } = decodeAndValidate(sourceFumen, clear);
  return withPcPattern(pattern, { board, clear, useHold, allowCountMode: true }, (piecesNeeded, depth) =>
    calculateChanceQueues({ board, pattern, depth, piecesNeeded, solver, useHold }));
}

function calculateChanceQueues({ board, pattern, depth, piecesNeeded, solver, useHold }) {
  const take = piecesNeeded + (useHold ? 1 : 0);
  // No suffix can be skipped here; retain the cheaper concrete expansion.
  if (depth <= take) {
    return solver.withProbabilitySession(() => {
      const queues = expandPattern(pattern);
      const solved = solveQueuesExistence({ board, queues, solver, useHold });
      const failedQueues = queues.filter((_, i) => !solved[i]);
      const total = queues.length, success = total - failedQueues.length;
      return { total, success, failed: failedQueues.length, failedQueues, percent: total ? 100 * success / total : 0 };
    });
  }
  const source = createPatternPrefixSource(pattern, take);
  if (source.total > BigInt(MAX_PATTERN_CASES)) throw new PatternExpansionError(MAX_PATTERN_CASES);
  return solver.withProbabilitySession(() => {
    let success = 0;
    const search = createChanceSearch();
    const failedQueues = [], batch = [];
    function flush() {
      if (!batch.length) return;
      const solved = solveQueuesExistence({ board, queues: batch.map(entry => entry.queue), solver, useHold }, search);
      for (let i = 0; i < batch.length; i++) {
        const entry = batch[i];
        if (solved[i]) success += Number(entry.weight);
        else for (const completion of entry.completions()) failedQueues.push(completion.queue);
      }
      batch.length = 0;
    }
    for (const entry of source.prefixes()) { batch.push(entry); if (batch.length >= MAX_PATTERN_CASES) flush(); }
    flush();
    const total = Number(source.total);
    return { total, success, failed: failedQueues.length, failedQueues, percent: total ? 100 * success / total : 0 };
  });
}

// Count-only keeps branch multiplicity, and expands at most the prefix that a
// PC can consume. Suffix permutations contribute exact integer weights.
export function calculateChanceCount({ sourceFumen, pattern, clear = 4, solver, useHold = true, maxBatchPrefixes }) {
  const { board } = decodeAndValidate(sourceFumen, clear);
  return calculateChanceCountFromBoard({ board, pattern, clear, solver, useHold, maxBatchPrefixes });
}

export function calculateChanceCountFromBoard({ board, pattern, clear = 4, solver, useHold = true, maxBatchPrefixes = MAX_PATTERN_CASES }) {
  validateBooleanOption("useHold", useHold);
  validateMaxBatchPrefixes(maxBatchPrefixes);
  const piecesNeeded = validatePcBoardAndPatternDepth(board, clear, parsePattern(pattern).depth);
  return countChancePrefixes({ board, pattern, piecesNeeded, solver, useHold, maxBatchPrefixes });
}

export function countChancePrefixes(input) {
  return input.solver.withProbabilitySession(() => chanceCountInSession(input));
}
function chanceCountInSession({ board, pattern, piecesNeeded, solver, useHold, maxBatchPrefixes }) {
  const take = piecesNeeded + (useHold ? 1 : 0);
  const source = createPatternPrefixSource(pattern, take);
  // For large suffix spaces, first prove PC with exactly req queue items.
  // A successful order stays playable after appending items (the last held
  // piece can swap with the new current piece). Only failures need req+1.
  const refineHold = useHold && source.total > 1000000n && source.depth >= take;
  const prefixLength = refineHold ? take - 1 : take;
  let success = 0n;
  let evaluatedPrefixes = 0;
  const batch = new Map();
  const search = createChanceSearch();
  function evaluate(entries) {
    const queues = [...entries.keys()];
    const solved = solveQueuesExistence({ board, queues, solver, useHold }, search);
    evaluatedPrefixes += queues.length;
    return { queues, solved };
  }
  function flush() {
    if (!batch.size) return;
    const { queues, solved } = evaluate(batch);
    const extended = new Map();
    function flushExtended() {
      if (!extended.size) return;
      const result = evaluate(extended);
      for (let i = 0; i < result.queues.length; i += 1) if (result.solved[i]) success += extended.get(result.queues[i]);
      extended.clear();
    }
    for (let i = 0; i < queues.length; i += 1) {
      const entry = batch.get(queues[i]);
      if (solved[i]) success += entry.weight;
      else if (refineHold) for (const extend of entry.extensions) for (const child of extend()) {
        extended.set(child.queue, (extended.get(child.queue) ?? 0n) + child.weight);
        if (extended.size >= maxBatchPrefixes) flushExtended();
      }
    }
    flushExtended();
    batch.clear();
  }
  for (const { queue, weight, extend } of source.prefixes(prefixLength)) {
    const entry = batch.get(queue) ?? { weight: 0n, extensions: [] };
    entry.weight += weight;
    if (refineHold) entry.extensions.push(extend);
    batch.set(queue, entry);
    if (batch.size >= maxBatchPrefixes) flush();
  }
  flush();
  const total = source.total;
  return {
    outputMode: 'count',
    total: bigIntToNumeric(total), success: bigIntToNumeric(success), failed: bigIntToNumeric(total - success),
    totalExact: total.toString(), successExact: success.toString(), failedExact: (total - success).toString(),
    percent: bigIntPercent(success, total),
    evaluatedPrefixes,
  };
}
