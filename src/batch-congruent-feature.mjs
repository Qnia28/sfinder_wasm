import { calculateTargetCoverCount } from './batch-cover-feature.mjs';
import { createPatternPrefixSource, validateMaxBatchPrefixes } from './pattern-prefix-source.mjs';
import { normalizeCoverMode } from './batch-orders.mjs';
import { MAX_PATTERN_CASES, PatternExpansionError } from './pattern.mjs';
import { CongruentLimitError, validateCongruentLimit } from './batch-wasm-backend.mjs';
import { encoder } from "./vendor/tetris-fumen/index.mjs";
import { coverTargets } from "./batch-cover.mjs";
import {
  batchReachability, validateMirror, solutionFromOps, createCongruentQueuePrefixes,
  findCongruentSolutions,
} from "./batch-setup.mjs";
import { fieldMasks } from "./batch-geometry.mjs";
import { popcount } from "./board.mjs";
import { solutionPage } from "./fumen.mjs";
import { expandPattern, expandPatternCasesInternal, normalizeFinderPattern, parsePattern } from "./pattern.mjs";
import { decodeSourceFumen, validateBooleanOption, validateClearHeight } from "./pc-input.mjs";

export async function calculateCongruent(input, context, ready, encode) {
  validateBooleanOption("useHold", input.useHold);
  validateBooleanOption("blueGarbage", input.blueGarbage);
  return generateCongruent(input, context, ready, encode);
}

function prepareCongruentPages(pages, clear, blueGarbage, depth) {
  const feasible = [];
  let maxFill = 0;
  let firstBadFill, shortest;
  for (const [i, page] of pages.entries()) {
    let { base, fill } = fieldMasks(page, clear);
    if (blueGarbage) {
      fill |= base;
      base = 0n;
    }
    const fillCells = popcount(fill);
    maxFill = Math.max(maxFill, fillCells);
    const pageNumber = (page.index ?? i) + 1;
    if (fillCells % 4 !== 0) {
      firstBadFill ??= { pageNumber, fillCells };
      continue;
    }
    const piecesNeeded = fillCells / 4;
    if (depth < piecesNeeded) {
      if (!shortest || piecesNeeded < shortest.piecesNeeded) shortest = { pageNumber, piecesNeeded };
      continue;
    }
    feasible.push({ base, fill });
  }
  if (feasible.length) return { preparedPages: feasible, maxFill };

  const prefix = pages.length > 1 ? `Fumen page ${(shortest ?? firstBadFill).pageNumber}: ` : "";
  if (shortest) {
    throw new RangeError(
      `${prefix}Should specify equal to or more than ${shortest.piecesNeeded} pieces: CurrentPieces=${depth}`,
    );
  }
  throw new RangeError(`${prefix}Fill block in field should be multiples of 4: FillCount=${firstBadFill.fillCells}`);
}

async function generateCongruent({
  sourceFumen,
  pattern,
  clear = 4,
  blueGarbage = false,
  useHold = true,
  maxSolutions = 20000,
}, context, ready, encode) {
  let { preparedPages, finderPattern } = context ?? {};
  if (!preparedPages) {
    validateCongruentLimit(maxSolutions);
    validateClearHeight(clear);
    const pages = decodeSourceFumen(sourceFumen);
    const { depth } = parsePattern(pattern);
    finderPattern = normalizeFinderPattern(pattern);
    preparedPages = prepareCongruentPages(pages, clear, blueGarbage, depth).preparedPages;
  }
  const queues = context?.queues ?? expandPattern(finderPattern);
  const reachability = await batchReachability(clear, "tetrio");
  ready?.();
  const out = [];
  const getQueuePrefixes = createCongruentQueuePrefixes(queues);
  reachability.withSession(() => {
  for (const { base, fill } of preparedPages) {
    const remaining = maxSolutions - out.length;
    let solutions;
    try {
      solutions = findCongruentSolutions({
        base,
        fill,
        queues,
        reachability,
        useHold,
        maxSolutions: remaining > 0 ? remaining : 1,
        getQueuePrefixes,
      });
    } catch (error) {
      if (error instanceof CongruentLimitError) throw new CongruentLimitError(maxSolutions, error.unit);
      throw error;
    }
    if (remaining === 0) {
      if (solutions.length > 0) throw new CongruentLimitError(maxSolutions);
      continue;
    }
    for (const solution of solutions) out.push({ ...solution, base });
  }
  });
  if (!out.length) throw new Error("no congruent solutions");
  encode?.();
  const fumen = context?.encode === false ? undefined : encoder.encode(out.map((solution) => solutionPage(
    solution.base,
    solutionFromOps(solution.operations),
    solution.comment,
    clear,
  )));
  return {
    normalizedPattern: finderPattern,
    pattern,
    solutions: out,
    solutionCount: out.length,
    ...(fumen === undefined ? {} : { fumen }),
  };
}

export async function calculateCongruentCover({
  sourceFumen, pattern, clear = 4, mode = 'normal', mirror = false,
  blueGarbage = false, useHold = true, outputMode = 'variants',
  maxSolutions = 20000, maxBatchPrefixes = 65536,
}, ready, encode) {
  validateMirror(mirror);
  validateBooleanOption("useHold", useHold);
  validateBooleanOption("blueGarbage", blueGarbage);
  if (!['variants','coverage','count'].includes(outputMode)) throw new RangeError(`unsupported congruent-cover outputMode '${outputMode}'`);
  validateClearHeight(clear);
  mode = normalizeCoverMode(mode);
  const context = { encode: outputMode === 'variants' };
  if (outputMode === 'count') {
    validateCongruentLimit(maxSolutions);
    validateMaxBatchPrefixes(maxBatchPrefixes);
    const pages = decodeSourceFumen(sourceFumen);
    const { depth } = parsePattern(pattern);
    context.finderPattern = normalizeFinderPattern(pattern);
    const { preparedPages, maxFill } = prepareCongruentPages(pages, clear, blueGarbage, depth);
    context.preparedPages = preparedPages;
    const take = Math.floor(maxFill / 4) + (useHold ? 1 : 0);
    const source = createPatternPrefixSource(context.finderPattern, take);
    const unique = new Set();
    for (const entry of source.prefixes()) {
      unique.add(entry.queue);
      if (unique.size > MAX_PATTERN_CASES) throw new PatternExpansionError(MAX_PATTERN_CASES);
    }
    context.queues = [...unique];
  }
  const congruent = await generateCongruent(
    { sourceFumen, pattern, clear, blueGarbage, useHold, maxSolutions }, context, ready);
  // Setup uses TETRIO; the subsequent cover must derive its own Jstris orders.
  const targets=congruent.solutions.map(({base,operations,comment,key})=>({base,operations,comment,key}));
  if(outputMode==='count'){
    const counted=await calculateTargetCoverCount({targets,pattern,clear,mode,mirror,useHold,maxBatchPrefixes});
    encode?.();
    return {...counted,solutionCount:congruent.solutionCount};
  }
  const reachability=await batchReachability(clear,'jstris');
  const result=coverTargets({targets,queues:expandPatternCasesInternal(congruent.normalizedPattern),height:clear,reachability,
    useHold,mirror,mode,coverageOnly:outputMode==='coverage'});
  encode?.();
  const common={mode:result.mode,mirror,covered:result.covered,total:result.total,
    failed:result.failed.length,failedQueues:result.failed,percent:result.total?result.covered/result.total*100:0,targets:result.targets};
  if(outputMode==='coverage')return {outputMode,normalizedPattern:congruent.normalizedPattern,pattern,solutionCount:congruent.solutionCount,...common};
  return {...congruent,...common};
}
