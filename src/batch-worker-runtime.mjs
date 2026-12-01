import{calculateCover,calculateCoverPercent,calculateCongruent,calculateCongruentCover}from'./batch-features.mjs';
import{pcSolver}from'./batch-feature-common.mjs';
import{retryableLoader}from'./promise-utils.mjs';
const fourLineSolver=retryableLoader(()=>pcSolver(4));
export async function runBatchWorkerRequest(r){switch(r.kind){case'cover':return calculateCover(r.input);case'coverpercent':return calculateCoverPercent(r.input,(r.input?.clear??4)===4?fourLineSolver:undefined);case'congruent':return calculateCongruent(r.input);case'congruentcover':return calculateCongruentCover(r.input);default:throw new Error(`unknown batch request ${r.kind}`)}}
