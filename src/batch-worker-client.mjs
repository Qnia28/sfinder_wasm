import { WorkerClient } from './worker-client.mjs';
import { decodeBatchResult } from './batch-worker-transfer.mjs';

export function createBatchWorker() {
  return new Worker(new URL('./batch.worker.mjs', import.meta.url), { type: 'module' });
}

export function createBatchWorkerClient(factory = createBatchWorker) {
  return new WorkerClient(factory, {
    requestMeta: { compactCovered: true },
    decodeResult: decodeBatchResult,
  });
}
