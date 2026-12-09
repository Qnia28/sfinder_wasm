import { WorkerClient } from './worker-client.mjs';

export function createPcWorker() {
  return new Worker(new URL('./pc.worker.mjs', import.meta.url), { type: 'module' });
}

export function createPcWorkerClient(factory = createPcWorker) {
  return new WorkerClient(factory);
}
