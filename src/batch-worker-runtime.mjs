import { calculateCover } from './batch-cover-feature.mjs';
import { calculateCoverPercent } from './batch-cover-percent-feature.mjs';
import { calculateCongruent, calculateCongruentCover } from './batch-congruent-feature.mjs';
import { pcSolver } from './batch-setup.mjs';
import { BATCH_INPUT_KEYS, validateWorkerInput } from './worker-input.mjs';
import { retryableLoader } from './promise-utils.mjs';

const fourLineSolver = retryableLoader(() => pcSolver(4));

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
  switch (kind) {
    case 'cover': return calculateCover(input, ready, encode);
    case 'cover-percent':
      return calculateCoverPercent(input, (input.clear ?? 4) === 4 ? fourLineSolver : undefined, ready, encode);
    case 'congruent': return calculateCongruent(input, undefined, ready, encode);
    case 'congruent-cover': return calculateCongruentCover(input, ready, encode);
  }
}
