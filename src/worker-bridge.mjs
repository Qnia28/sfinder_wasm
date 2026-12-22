// Node worker_threads / browser Worker plumbing shared by every internal worker.
// Leaf module: it must not import project code.
export const isNodeRuntime = typeof process !== 'undefined' && !!process.versions?.node;

// A variable specifier keeps browser bundlers (Vite) from resolving the Node built-in.
const workerThreadsName = 'node:worker_threads';
let workerThreads;
const loadWorkerThreads = () => workerThreads ??= import(/* @vite-ignore */ workerThreadsName);

// Vite bundles a browser worker only from a literal `new Worker(new URL('./x.mjs',
// import.meta.url), { type: 'module' })` in the host module, so hosts pass that
// expression as `browserWorker`; Node spawns `url` directly. `create` replaces
// both with an injected Worker of the current runtime (bench diagnostics).
// Node `exit` has no browser equivalent, so `onExit` only fires in Node.
export async function spawnModuleWorker(url, {
  onMessage,
  onError,
  onExit = null,
  decodeErrorMessage = 'worker message decode failed',
  errorMessage = 'worker failed',
  browserWorker,
  create = null,
} = {}) {
  const worker = create ? create()
    : isNodeRuntime ? new (await loadWorkerThreads()).Worker(url, { execArgv: [] })
      : browserWorker();
  const decodeFailed = () => onError(new Error(decodeErrorMessage));
  if (isNodeRuntime) {
    worker.on('message', onMessage);
    worker.on('messageerror', decodeFailed);
    worker.on('error', onError);
    if (onExit) worker.on('exit', onExit);
  } else {
    worker.onmessage = event => onMessage(event.data);
    worker.onmessageerror = decodeFailed;
    worker.onerror = event => {
      event.preventDefault?.();
      onError(new Error(event.message || errorMessage));
    };
  }
  let termination;
  return {
    postMessage: (data, transfer) => worker.postMessage(data, transfer),
    terminate: () => termination ??= (async () => worker.terminate())(),
  };
}

export async function attachWorkerEndpoint(onMessage, { once = false } = {}) {
  if (isNodeRuntime) {
    const port = (await loadWorkerThreads()).parentPort;
    port[once ? 'once' : 'on']('message', onMessage);
    return (data, transfer) => port.postMessage(data, transfer);
  }
  globalThis.onmessage = event => {
    if (once) globalThis.onmessage = null;
    onMessage(event.data);
  };
  return (data, transfer) => globalThis.postMessage(data, transfer);
}

// Public error envelope. `stack` stays in the worker: it carries local file paths.
export function serializeWorkerError(error) {
  const payload = {
    name: typeof error?.name === 'string' && error.name ? error.name : 'Error',
    message: typeof error?.message === 'string' ? error.message : String(error),
  };
  if (typeof error?.code === 'string' && error.code) payload.code = error.code;
  const details = cloneableDetails(error?.details);
  if (details) payload.details = details;
  return payload;
}

function cloneableDetails(details) {
  if (details === null || typeof details !== 'object') return undefined;
  const proto = Object.getPrototypeOf(details);
  if (proto !== Object.prototype && proto !== null) return undefined;
  // JSON drops functions and symbols; cycles and BigInt drop the whole field.
  try { return JSON.parse(JSON.stringify(details)); } catch { return undefined; }
}

export function deserializeWorkerError(payload) {
  const error = new Error(payload?.message ?? 'worker error');
  error.name = payload?.name ?? 'Error';
  if (payload?.code !== undefined) error.code = payload.code;
  if (payload?.details !== undefined) error.details = payload.details;
  return error;
}

// Request/response endpoint of the public PC and Batch workers. Progress is
// posted only when the request opted in; otherwise `runRequest` gets null.
export async function attachRpcWorker(runRequest, encodeResult) {
  const send = await attachWorkerEndpoint(async request => {
    const { id } = request;
    const emitProgress = request.progress === true
      ? (phase, detail) => send({ id, type: 'progress', phase, ...(detail ? { detail } : {}) })
      : null;
    try {
      const value = await runRequest(request, emitProgress);
      const encoded = encodeResult?.(request, value);
      send({ id, type: 'result', value: encoded ? encoded.value : value }, encoded?.transfer);
    } catch (error) {
      send({ id, type: 'error', error: serializeWorkerError(error) });
    }
  });
}
