import { loadWasmModule } from './pc-wasm-backend.mjs';
import { spawnModuleWorker } from './worker-bridge.mjs';

const AUTO_BUDGETS = { first: 50_000, cp: 5, second: 500_000 };

export class QualityBatch {
  #queue = [];
  #later = [];
  #finished;
  #controller = new AbortController();
  #limit;
  #signal;
  #onAbort = () => this.#cancel(this.#signal.reason);

  constructor(limit, signal = null) {
    this.#limit = limit === 'auto' ? 4 : limit;
    this.#signal = signal;
    this.slots = [];
  }

  submit(job) {
    return this.#enqueue({ job });
  }

  submitAuto(job) {
    return this.#enqueue({ job, step: 1, rustFailure: null, cpFailure: null });
  }

  #enqueue(task) {
    if (this.#finished) throw new Error('quality batch has already started');
    const { promise: qualityPending, resolve, reject } = deferred();
    if (this.#signal?.aborted) reject(this.#signal.reason);
    else this.#queue.push({ ...task, resolve, reject, order: this.#queue.length });
    return { qualityPending };
  }

  finish() {
    return this.#finished ??= Promise.resolve().then(() => this.#run());
  }

  async #run() {
    const signal = this.#controller.signal;
    try {
      this.#signal?.throwIfAborted();
      this.#signal?.addEventListener('abort', this.#onAbort, { once: true });
      const count = this.#queue.length;
      if (count === 1 && !this.#queue[0].step) {
        await this.#runJob(this.#queue.shift(), null);
      } else if (count) {
        const cores = globalThis.navigator?.hardwareConcurrency || 4;
        const size = Math.min(count, this.#limit, 4, Math.max(1, Math.floor(cores / 2)));
        this.slots = createSlots(size, error => this.#cancel(error));
        await this.#drain();
        if (this.#later.length) {
          // Release all first-pass Rust heaps before starting any CP workers.
          await Promise.all(this.slots.map(slot => slot.close()));
          this.#queue = this.#later.splice(0).sort((a, b) => b.job.entries - a.job.entries || a.order - b.order);
          await this.#drain();
        }
      }
    } catch (error) {
      this.#cancel(error);
    } finally {
      await Promise.allSettled(this.slots.map(slot => slot.close()));
      this.#signal?.removeEventListener('abort', this.#onAbort);
    }
    signal.throwIfAborted();
  }

  #drain() {
    return Promise.all(this.slots.map(async slot => {
      while (this.#queue.length) await this.#runJob(this.#queue.shift(), slot);
    }));
  }

  async #runJob(task, slot) {
    const signal = this.#controller.signal;
    const startRust = slot && (payload => {
      signal.throwIfAborted();
      return slot.start(payload);
    });
    try {
      if (task.step) {
        const first = task.step === 1;
        if (first) task.job.onDispatch?.();
        do {
          const proof = await runStep(task, slot, startRust, signal);
          signal.throwIfAborted();
          if (proof) return task.resolve(proof);
        } while (!first);
        this.#later.push(task);
      } else {
        const value = await task.job.run(startRust, signal);
        await slot?.stop();
        signal.throwIfAborted();
        task.resolve(value);
      }
    } catch (error) {
      this.#cancel(error);
      task.reject(signal.reason);
    }
  }

  #cancel(reason) {
    if (this.#controller.signal.aborted) return;
    this.#controller.abort(reason);
    const error = this.#controller.signal.reason;
    for (const task of [...this.#queue.splice(0), ...this.#later.splice(0)]) task.reject(error);
    for (const slot of this.slots) void slot.close(error);
  }
}

async function runStep(task, slot, startRust, signal) {
  const { job, step, rustFailure, cpFailure } = task;
  const { first, cp, second } = job.budgets ?? AUTO_BUDGETS;
  const rust = step === 1 || step === 3;
  let handle, value, outcome = 'ERROR';
  try {
    signal.throwIfAborted();
    handle = rust
      ? job.startRust(startRust, cpFailure !== null ? null : step === 1 ? first : second)
      : job.startCp(signal, step === 2 ? cp : undefined, task.resume);
    value = await handle.promise;
    signal.throwIfAborted();
    if (rust && cpFailure === null && value?.completed === false && !value.error) {
      outcome = 'BUDGET';
      task.step++;
      return;
    }
    if (step === 2 && value?.status === 'PAUSED' && value.resume) {
      task.resume = value.resume;
      task.step = 3;
      outcome = 'PAUSED';
      return;
    }
    if (!value?.completed) {
      outcome = 'INCOMPLETE';
      throw new Error(value?.status ?? 'quality proof incomplete');
    }
    outcome = 'INVALID';
    if (!rust && !value.qualityComplete) throw new Error('CP result lacks exact quality proof');
    const result = job.validate(value);
    outcome = 'EXACT';
    return { result, engine: rust ? 'rust' : 'cpsat', step, cpFailure, rustFailure };
  } catch (error) {
    signal.throwIfAborted();
    if (rust) task.rustFailure = String(error);
    else task.cpFailure = String(error);
    if (task.rustFailure !== null && task.cpFailure !== null) {
      throw new AggregateError([task.rustFailure, task.cpFailure], 'both quality solvers failed');
    }
    // A failed engine is never retried. The other engine has no handoff budget.
    task.step = rust ? 4 : 3;
  } finally {
    await handle?.stop();
    if (step === 3) await slot.close();
    job.onStep?.(step, value, outcome);
  }
}

function createSlots(size, fail) {
  let runtime;
  const getRuntime = () => runtime ??= loadWasmModule();
  return Array.from({ length: size }, () => new RustThresholdSlot(getRuntime, fail));
}

class RustThresholdSlot {
  // { spawned: Promise<Worker handle>, module } while warm; `module` is sent with the first job only.
  #worker = null;
  #runtime;
  #fail;
  #active = null;
  #termination;

  constructor(runtime, fail) {
    this.#runtime = runtime;
    this.#fail = fail;
  }

  start(payload) {
    const task = deferred();
    this.#active = task;
    void this.#dispatch(payload, task).catch(error => {
      if (this.#active === task) this.stop(error);
    });
    return {
      promise: task.promise,
      stop: async reason => this.#active === task ? this.stop(reason) : task.termination,
    };
  }

  stop(reason = new Error('quality solver stopped')) {
    const task = this.#active;
    if (!task) return this.#termination;
    this.#active = null;
    task.reject(reason);
    task.termination = this.#terminate();
    return task.termination;
  }

  close(reason) {
    return this.#active ? this.stop(reason) : this.#terminate();
  }

  async #dispatch({ keys, offsets, ids, qualities, count, seedKeys, seedIds, anyTie, stateBudget, transferOwnership }, task) {
    if (!this.#worker) {
      const module = await this.#runtime();
      if (this.#active !== task) return;
      this.#worker = { spawned: this.#spawn(), module };
    }
    const slot = this.#worker;
    const worker = await slot.spawned;
    // A stop during spawning has already terminated this Worker through #terminate().
    if (this.#active !== task || this.#worker !== slot) return;

    // Only the caller knows whether CP or another consumer still needs the CSR.
    if (transferOwnership !== true) {
      offsets = offsets.slice();
      ids = ids.slice();
      qualities = qualities.slice();
    }
    const buffers = [...new Set([offsets.buffer, ids.buffer, qualities.buffer])];
    const module = slot.module;
    slot.module = undefined;
    worker.postMessage({ persistent: true, engine: 'threshold', module,
      payload: { keys, offsets, ids, qualities, count, seedKeys, seedIds, anyTie, stateBudget } }, buffers);
  }

  #spawn() {
    let spawned;
    const live = () => this.#worker?.spawned === spawned;
    const fail = error => {
      if (!live()) return;
      if (this.#active) this.stop(error);
      else this.#fail(error);
    };
    const receive = ({ result, error }) => {
      if (!live()) return;
      if (!this.#active) { fail(new Error('unexpected quality worker response')); return; }
      if (error) {
        this.stop(Object.assign(new Error(error.message), { name: error.name ?? 'Error' }));
        return;
      }
      const task = this.#active;
      this.#active = null;
      task.resolve(result);
    };
    spawned = spawnModuleWorker(new URL('./quality-solver.worker.mjs', import.meta.url), {
      browserWorker: () => new Worker(new URL('./quality-solver.worker.mjs', import.meta.url), { type: 'module' }),
      onMessage: receive,
      onError: fail,
      onExit: code => fail(new Error(`quality worker exited: ${code}`)),
      decodeErrorMessage: 'quality worker message decode failed',
      errorMessage: 'quality worker failed',
    });
    return spawned;
  }

  #terminate() {
    if (this.#worker) {
      const { spawned } = this.#worker;
      this.#worker = null;
      // A failed spawn already rejected its task through #dispatch.
      this.#termination = spawned.then(worker => worker.terminate(), () => {});
      this.#termination.catch(this.#fail);
    }
    return this.#termination;
  }
}

function deferred() {
  let resolve, reject;
  const promise = new Promise((accept, fail) => { resolve = accept; reject = fail; });
  promise.catch(() => {});
  return { promise, resolve, reject };
}
