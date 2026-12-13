// Original sfinder-wasm adapter, Apache-2.0. Runtime notices: third_party/.
import { deserializeWorkerError, spawnModuleWorker } from './worker-bridge.mjs';

export const CPSAT_SIZE_PARAMETERS = Object.freeze({
  numWorkers: 2, subsolvers: Object.freeze(['max_lp']), randomSeed: 1,
  addZeroHalfCuts: false, useSatInprocessing: false,
});

export function isCpsatSupported() {
  return typeof SharedArrayBuffer === 'function'
    && typeof WebAssembly.Suspending === 'function'
    && typeof WebAssembly.promising === 'function'
    // A browser may expose SharedArrayBuffer while its context is not isolated.
    // Node has no crossOriginIsolated property and does not require COOP/COEP.
    && globalThis.crossOriginIsolated !== false;
}

export function assertCpsatSupported(optionName = 'sizeSolver') {
  if (!isCpsatSupported()) {
    const alternatives = optionName === 'qualitySolver'
      ? 'qualitySolver="auto" or "rust"'
      : 'sizeSolver="auto", "rust", or "highs"';
    throw new Error(`CP-SAT requires WebAssembly JSPI, SharedArrayBuffer and browser cross-origin isolation. Use ${alternatives}; in browsers enable COOP/COEP, or in Node enable --experimental-wasm-stack-switching.`);
  }
}

export async function solveKernelSizeWithCpsat(kernel, { signal = null } = {}) {
  signal?.throwIfAborted();
  if (!kernel.cases.length) return {count: kernel.forced.length, selected: [...kernel.forced], backend: 'kernel', searchedStates: 0};
  assertCpsatSupported();
  let resolve, reject;
  const reply = new Promise((accept, fail) => { resolve = accept; reject = fail; });
  const worker = await spawnModuleWorker(new URL('./cpsat-size.worker.mjs', import.meta.url), {
    browserWorker: () => new Worker(new URL('./cpsat-size.worker.mjs', import.meta.url), {type: 'module'}),
    onMessage: data => data.error ? reject(deserializeWorkerError(data.error)) : resolve(data.result),
    onError: reject,
    onExit: code => reject(new Error('CP-SAT worker exited before a result: ' + code)),
    decodeErrorMessage: 'CP-SAT result could not be decoded',
    errorMessage: 'CP-SAT worker failed',
  });
  let abort;
  try {
    abort = () => reject(signal.reason ?? new Error('CP-SAT size cancelled'));
    signal?.addEventListener('abort', abort, { once: true });
    if (signal?.aborted) abort();
    else worker.postMessage(kernel);
    const result = await reply;
    const chosen = new Set(result.selected);
    if (result.status !== 'OPTIMAL' || result.count !== result.proofBound || chosen.size !== result.count
        || !kernel.forced.every(id => chosen.has(id))
        || !result.selected.every(id => kernel.forced.includes(id) || kernel.solutionIds.includes(id))
        || !kernel.cases.every(row => row.some(id => chosen.has(kernel.solutionIds[id])))) {
      throw new Error('CP-SAT returned an invalid cover size proof or witness');
    }
    return result;
  } finally {
    signal?.removeEventListener('abort', abort);
    await worker.terminate();
  }
}
