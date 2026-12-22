import { runBatchWorkerRequest } from './batch-worker-runtime.mjs';
import { encodeBatchResult } from './batch-worker-transfer.mjs';
import { attachRpcWorker } from './worker-bridge.mjs';

await attachRpcWorker(runBatchWorkerRequest, encodeBatchResult);
