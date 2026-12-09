import { loadWasmModule } from './pc-wasm-backend.mjs';
import { coverageUniverse, packCoverageRows } from './cover-matrix.mjs';
import { spawnModuleWorker } from './worker-bridge.mjs';

export function prepareQualitySolverInput(coverage, qualityFor, count, seedKeys) {
  const { keys, keyIndex, rawCases } = coverageUniverse(coverage);
  const packed = packCoverageRows(rawCases, keyIndex, qualityFor);
  // The host already owns the key index, so workers receive candidate IDs directly.
  const seedIds = seedKeys.map(key => {
    const id = keyIndex.get(key);
    if (id === undefined) throw new Error(`fixed-count seed key is not a candidate: ${key}`);
    return id;
  });
  return { keys: [...keys], offsets: packed.offsets, ids: packed.ids, qualities: packed.qualities, count,
    seedKeys: [...seedKeys], seedIds };
}

export function startQualityWorker(engine, payload, { limitMs = null, signal = null, createWorker, onHeartbeat = null } = {}) {
  if (limitMs !== null && (!Number.isFinite(limitMs) || limitMs <= 0)) throw new Error('invalid quality time limit');
  let worker, spawning, ended = false, rejectPromise, abort, deadline;
  let termination = Promise.resolve();
  const stop = async reason => {
    if (ended) return termination;
    ended = true; clearTimeout(deadline); signal?.removeEventListener('abort', abort);
    rejectPromise?.(reason ?? new Error('quality solver stopped'));
    // A Worker still being spawned is terminated as soon as it exists.
    termination = worker ? worker.terminate()
      : Promise.resolve(spawning).then(spawned => spawned?.terminate(), () => {});
    return termination;
  };
  const promise = new Promise((resolve, reject) => {
    rejectPromise = reject;
    abort = () => { void stop(signal.reason ?? new Error('quality search cancelled')); };
    signal?.addEventListener('abort', abort, { once: true });
    if (signal?.aborted) { abort(); return; }
    const fail = error => { reject(error); void stop(error); };
    const receive = data => {
      if (ended || data.started) return;
      // A CP heartbeat is progress, never a reply: it must not settle or stop this engine.
      if (data.heartbeat) {
        onHeartbeat?.(data.heartbeat);
        return;
      }
      if (data.error) reject(Object.assign(new Error(data.error.message), { name: data.error.name ?? 'Error' }));
      else resolve(data.result);
      // Reclaim a finished/failed CP worker even while Rust keeps searching.
      void stop();
    };
    spawning = (async () => {
      const module = engine === 'cpsat' ? null : await loadWasmModule();
      if (ended) return null;
      return spawnModuleWorker(new URL('./quality-solver.worker.mjs', import.meta.url), {
        browserWorker: () => new Worker(new URL('./quality-solver.worker.mjs', import.meta.url), { type: 'module' }),
        create: createWorker,
        onMessage: receive,
        onError: fail,
        onExit: code => { if (!ended) fail(new Error('quality solver exited: ' + code)); },
        decodeErrorMessage: 'quality result decode failed',
        errorMessage: 'quality worker error',
      }).then(spawned => {
        if (ended) return spawned;
        worker = spawned;
        if (engine === 'cpsat' && limitMs !== null) deadline = setTimeout(() => { void stop(new Error('CP-SAT quality time limit reached')); }, limitMs + 1000);
        // Copy only when this engine starts. CP is not initialized or transferred on easy inputs.
        const copy = { ...payload, offsets: payload.offsets.slice(), ids: payload.ids.slice(), qualities: payload.qualities.slice() };
        worker.postMessage({ persistent: false, engine, module, payload: copy, limitMs },
          [copy.offsets.buffer, copy.ids.buffer, copy.qualities.buffer]);
        return spawned;
      });
    })();
    spawning.catch(fail);
  });
  promise.catch(() => {});
  return { promise, stop };
}
