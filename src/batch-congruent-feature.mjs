import { calculateTargetCoverCount } from './batch-cover-feature.mjs';
import { createPatternPrefixSource, validateMaxBatchPrefixes } from './pattern-prefix-source.mjs';
import { normalizeCoverMode } from './batch-orders.mjs';
import { MAX_PATTERN_CASES, PatternExpansionError } from './pattern.mjs';
import { CongruentLimitError, validateCongruentLimit } from './batch-wasm-backend.mjs';
import { encoder } from "tetris-fumen";
import { coverTargets } from "./batch-cover.mjs";
import {
  batchReachability, validateMirror, solutionFromOps, createCongruentQueuePrefixes,
  findCongruentSolutions,
} from "./batch-setup.mjs";
import { fieldMasks } from "./batch-geometry.mjs";
import { solutionPage } from "./fumen.mjs";
import { expandPattern, expandPatternCasesInternal, normalizeFinderPattern } from "./pattern.mjs";
import { decodeSourceFumen, validateClearHeight } from "./pc-input.mjs";

export async function calculateCongruent({
  sourceFumen,
  pattern,
  clear = 4,
  blueGarbage = false,
  useHold = true,
  _keepVariants = false,
  maxSolutions = 20000,
}, context, ready, encode) {
  validateCongruentLimit(maxSolutions);
  validateClearHeight(clear);
  const pages = context?.pages ?? decodeSourceFumen(sourceFumen);
  const finderPattern = normalizeFinderPattern(pattern);
  const queues = context?.queues ?? expandPattern(finderPattern);
  const reachability = await batchReachability(clear, "tetrio");
  ready?.();
  const out = [];
  const getQueuePrefixes = createCongruentQueuePrefixes(queues);
  reachability.withSession(() => {
  for (const page of pages) {
    let { base, fill } = fieldMasks(page, clear);
    if (blueGarbage) {
      fill |= base;
      base = 0n;
    }
    const remaining = maxSolutions - out.length;
    let solutions;
    try {
      solutions = findCongruentSolutions({
        base,
        fill,
        queues,
        height: clear,
        reachability,
        useHold,
        maxSolutions: remaining > 0 ? remaining : 1,
        keepVariants: _keepVariants,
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
    for (const solution of solutions) {
      if (_keepVariants) {
        out.push({ ...solution, base });
      } else {
        const { variants, ...publicSolution } = solution;
        out.push({ ...publicSolution, base });
      }
    }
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
  if (!['variants','coverage','count'].includes(outputMode)) throw new RangeError(`unsupported congruent-cover outputMode '${outputMode}'`);
  validateClearHeight(clear);
  mode = normalizeCoverMode(mode);
  if (outputMode === 'count') validateMaxBatchPrefixes(maxBatchPrefixes);
  let pages, queues;
  if (outputMode === 'count') {
    pages = decodeSourceFumen(sourceFumen);
    let take=0;
    for(const page of pages){
      const masks=fieldMasks(page,clear);let bits=masks.fill|(blueGarbage?masks.base:0n),cells=0;
      for(;bits;bits&=bits-1n)cells++;
      take=Math.max(take,Math.floor(cells/4)+(useHold?1:0));
    }
    const source=createPatternPrefixSource(normalizeFinderPattern(pattern),take),unique=new Set();
    for(const entry of source.prefixes()){
      unique.add(entry.queue);
      if(unique.size>MAX_PATTERN_CASES)throw new PatternExpansionError(MAX_PATTERN_CASES);
    }
    queues=[...unique];
  }
  const congruent = await calculateCongruent({sourceFumen,pattern,clear,blueGarbage,useHold,maxSolutions},
    {pages,queues,encode:outputMode==='variants'}, ready);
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
