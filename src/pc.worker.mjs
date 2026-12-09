import { runPcWorkerRequest } from './pc-worker-runtime.mjs';
import { attachRpcWorker } from './worker-bridge.mjs';

await attachRpcWorker(runPcWorkerRequest);
