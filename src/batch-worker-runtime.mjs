import { calculateCover } from './batch-cover-feature.mjs';
import { calculateCoverPercent } from './batch-cover-percent-feature.mjs';
import { calculateCongruent, calculateCongruentCover } from './batch-congruent-feature.mjs';
import { BATCH_INPUT_KEYS, validateWorkerInput } from './worker-input.mjs';
import { loadBatchWasm } from './batch-wasm-backend.mjs';
import { resetPcSolvers, solverByHeight } from './pc-solver-cache.mjs';

// A trapped instance keeps its leaked memory and can fail later requests.
function resetBatchInstances() {
  loadBatchWasm.reset();
  resetPcSolvers();
}

const renamedKinds = new Map([['coverpercent', 'cover-percent'], ['congruentcover', 'congruent-cover']]);

function rejectLegacyBatchRequest(kind) {
  if (renamedKinds.has(kind)) throw new RangeError(`batch request kind '${kind}' was renamed in 4.0; use '${renamedKinds.get(kind)}'`);
}

export async function runBatchWorkerRequest({ kind, input }, emitProgress = null) {
  rejectLegacyBatchRequest(kind);
  validateWorkerInput(BATCH_INPUT_KEYS, kind, input);
  const ready = emitProgress && (() => {
    emitProgress('ready', { clear: input.clear ?? 4 });
    emitProgress('solve');
  });
  const encode = emitProgress && (() => emitProgress('encode'));
  try {
    switch (kind) {
      case 'cover': return await calculateCover(input, ready, encode);
      case 'cover-percent':
        return await calculateCoverPercent(input, (input.clear ?? 4) === 4 ? () => solverByHeight(4) : undefined, ready, encode);
      case 'congruent': return await calculateCongruent(input, undefined, ready, encode);
      case 'congruent-cover': return await calculateCongruentCover(input, ready, encode);
    }
  } catch (error) {
    if (error instanceof WebAssembly.RuntimeError) resetBatchInstances();
    throw error;
  }
}
