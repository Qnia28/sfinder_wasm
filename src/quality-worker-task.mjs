import { createCoverWasmSolver } from './pc-wasm-backend.mjs';
import { keyedQualityResult, solveQualityAtSizePacked } from './pc-wasm-cover.mjs';
import { isNodeRuntime } from './worker-bridge.mjs';

// One-shot request (`startQualityWorker`, bench memory worker): the host terminates the Worker after one reply.
export async function runQualityWorkerTask({ engine, module, payload, limitMs }, send, trace, onHeartbeat = null) {
  let solver, api, response;
  try {
    trace?.('worker-payload-ready');
    const { keys, offsets, ids, qualities, count } = payload;
    if (engine === 'cpsat') {
      const { assertCpsatSupported } = await import('./cpsat-size-solver.mjs'); assertCpsatSupported('qualitySolver');
      const started = performance.now(), nodeApi = './vendor/ortools/node/cp-sat.js';
      api = isNodeRuntime ? await import(/* @vite-ignore */ nodeApi) : await import('./vendor/ortools/browser/cp-sat.js');
      const { solveCpsatQualityModel } = await import('./cpsat-quality-model.mjs');
      trace?.('rows-expand-begin');
      const rows = Array.from({ length: offsets.length - 1 }, (_, r) => {
        const row = []; for (let i = offsets[r]; i < offsets[r + 1]; i++) row.push([ids[i], qualities[i]]); return row;
      });
      trace?.('rows-expand-end', { rows: rows.length, edges: ids.length });
      const remaining = limitMs === null ? null : limitMs - (performance.now() - started);
      const result = remaining === null || remaining > 0
        ? await solveCpsatQualityModel({ keys, rows, count, seed: seedIdsFor(payload), matrix: payload },
          api, { limitMs: remaining, anyTie: payload.anyTie, onProgress: onHeartbeat })
        : { completed: false, status: 'TIMEOUT' };
      response = { result };
    } else {
      const instance = await WebAssembly.instantiate(module, {}); solver = createCoverWasmSolver(instance.exports);
      const seedIds = seedIdsFor(payload);
      send({ started: true });
      trace?.('threshold-native-enter', { wasmBytes:instance.exports.memory.buffer.byteLength });
      const result = solveQualityAtSizePacked(solver, payload, keys.length, count,
        { integrated: engine === 'integrated', seedIds });
      trace?.('threshold-native-return', { wasmBytes:instance.exports.memory.buffer.byteLength });
      response = { result: result && keyedQualityResult(result, keys) };
    }
  } catch (error) { response = { error: { name: error.name, message: error.message } }; }
  finally {
    solver?.close();
    try { await api?.terminateLoadedRuntimeThreads(); } catch (error) { response = { error: { message: 'CP cleanup failed: ' + String(error) } }; }
  }
  return response;
}

// Persistent `RustThresholdSlot` job on a solver the Worker keeps between jobs.
export function runPersistentThresholdTask(solver, payload) {
  try {
    const { keys, count, stateBudget, anyTie = false } = payload;
    const result = solveQualityAtSizePacked(solver, payload, keys.length, count,
      { seedIds: seedIdsFor(payload), stateBudget, anyTie });
    return { result: result && keyedQualityResult(result, keys) };
  } catch (error) {
    return { error: { name: error.name, message: error.message } };
  }
}

// Hosts that hold the key index send `seedIds`; otherwise scan keys once for
// the K seeds instead of indexing every candidate.
function seedIdsFor({ keys, seedKeys, seedIds }) {
  if (seedIds) return seedIds;
  const found = new Map(seedKeys.map(key => [key, undefined]));
  for (let id = 0, missing = found.size; missing && id < keys.length; id++) {
    if (found.has(keys[id]) && found.get(keys[id]) === undefined) { found.set(keys[id], id); missing--; }
  }
  return seedKeys.map(key => {
    const id = found.get(key);
    if (id === undefined) throw new Error(`fixed-count seed key is not a candidate: ${key}`);
    return id;
  });
}
