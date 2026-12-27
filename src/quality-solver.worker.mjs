import { createCoverWasmSolver } from './pc-wasm-backend.mjs';
import { runPersistentThresholdTask, runQualityWorkerTask } from './quality-worker-task.mjs';
import { attachWorkerEndpoint } from './worker-bridge.mjs';

// A RustThresholdSlot sends `module` only with its first job and reuses this solver until it terminates the Worker.
let persistentSolver;

const send = await attachWorkerEndpoint(request => {
  if (!request.persistent) {
    void runQualityWorkerTask(request, send).then(send);
    return;
  }
  // Instantiation stays outside the job's error reply: a failure surfaces as a Worker error.
  if (request.module) persistentSolver = createCoverWasmSolver(new WebAssembly.Instance(request.module, {}).exports);
  send(runPersistentThresholdTask(persistentSolver, request.payload));
});
