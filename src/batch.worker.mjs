import { runBatchWorkerRequest } from './batch-worker-runtime.mjs';
import { attachRpcWorker } from './worker-bridge.mjs';

await attachRpcWorker(runBatchWorkerRequest);
