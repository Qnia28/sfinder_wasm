import { loadWasmModule } from './pc-wasm-backend.mjs';
import { spawnModuleWorker } from './worker-bridge.mjs';

const HEARTBEAT_KINDS = new Set(['model-ready', 'stage-start', 'attempt-return', 'stage-complete']);

export class QualityBatch {
  #queue = [];
  #finished;
  #controller = new AbortController();
  #limit;
  #signal;
  #auto;
  #onAbort = () => this.#cancel(this.#signal.reason);

  constructor(limit, signal = null) {
    this.#limit = limit === 'auto' ? 4 : limit;
    this.#signal = signal;
    this.slots = [];
  }

  submit(job) {
    if (this.#finished) throw new Error('quality batch has already started');
    const { promise: qualityPending, resolve, reject } = deferred();
    if (this.#signal?.aborted) reject(this.#signal.reason);
    else this.#queue.push({ job, resolve, reject });
    return { qualityPending };
  }

  submitAuto(job) {
    this.#auto ??= new QualityScheduler(this.#limit, this.#signal);
    return this.#auto.submit(job);
  }

  finish() {
    return this.#finished ??= this.#auto ? this.#auto.finish() : Promise.resolve().then(() => this.#run());
  }

  async #run() {
    const signal = this.#controller.signal;
    try {
      this.#signal?.throwIfAborted();
      this.#signal?.addEventListener('abort', this.#onAbort, { once: true });
      const count = this.#queue.length;
      if (count === 1) {
        await this.#runJob(this.#queue.shift(), null);
      } else if (count > 1) {
        const cores = globalThis.navigator?.hardwareConcurrency || 4;
        const size = Math.min(count, this.#limit, 4, Math.max(1, Math.floor(cores / 2)));
        this.slots = createSlots(size, error => this.#cancel(error));
        await Promise.all(this.slots.map(async slot => {
          while (this.#queue.length) await this.#runJob(this.#queue.shift(), slot);
        }));
      }
    } catch (error) {
      this.#cancel(error);
    } finally {
      await Promise.allSettled(this.slots.map(slot => slot.close()));
      this.#signal?.removeEventListener('abort', this.#onAbort);
    }
    signal.throwIfAborted();
  }

  async #runJob(task, slot) {
    const signal = this.#controller.signal;
    const startRust = slot && (payload => {
      signal.throwIfAborted();
      return slot.start(payload);
    });
    try {
      const value = await task.job.run(startRust, signal);
      await slot?.stop();
      signal.throwIfAborted();
      task.resolve(value);
    } catch (error) {
      this.#cancel(error);
      task.reject(signal.reason);
    }
  }

  #cancel(reason) {
    if (this.#controller.signal.aborted) return;
    this.#controller.abort(reason);
    const error = this.#controller.signal.reason;
    for (const task of this.#queue.splice(0)) task.reject(error);
    for (const slot of this.slots) void slot.close(error);
  }
}

function createSlots(size, fail) {
  let runtime;
  const getRuntime = () => runtime ??= loadWasmModule();
  return Array.from({ length: size }, () => new RustThresholdSlot(getRuntime, fail));
}

// Only CP-capable Auto jobs enter this dispatcher. A handle belongs to one
// piece, but its Rust slot is returned as soon as that particular search ends.
export class QualityScheduler {
  #pieces = [];
  #slots = [];
  #available = [];
  #events = [];
  #wake;
  #finished;
  #signal;
  #cores;
  #width;
  #order = 0;

  constructor(limit = 'auto', signal = null) {
    this.#signal = signal;
    this.#cores = globalThis.navigator?.hardwareConcurrency || 4;
    this.#width = Math.min(limit === 'auto' ? 4 : limit, 4, Math.max(1, Math.floor(this.#cores / 2)));
  }

  submit(job) {
    if (this.#finished) throw new Error('quality scheduler has already started');
    const completion = deferred();
    this.#pieces.push({ job, completion, needs: job.directCpsat ? 'direct-cp' : 'rust',
      rust: null, cp: null, rustFailure: null, cpFailure: null, dispatched: false,
      cpStarted: false, stallRescued: false });
    return { qualityPending: completion.promise };
  }

  finish() {
    return this.#finished ??= Promise.resolve().then(() => this.#run());
  }

  #enqueue(action) {
    this.#events.push(action);
    this.#wake?.();
  }

  async #run() {
    let abortCleanup;
    const onAbort = () => {
      abortCleanup = this.#stopAll();
      abortCleanup.catch(() => {}); // Joined in finally, even if dispatch is waiting on another termination.
      this.#wake?.();
    };
    this.#signal?.addEventListener('abort', onAbort, { once: true });
    this.#slots = createSlots(Math.min(this.#width, this.#pieces.length),
      error => this.#enqueue(() => { throw error; }));
    this.#available = [...this.#slots];
    try {
      while (this.#pieces.some(p => p.needs !== 'done')) {
        this.#signal?.throwIfAborted();
        const event = this.#events.shift();
        if (event) {
          await event();
          continue;
        }
        const dispatched = this.#dispatchNext();
        if (dispatched === true) continue;
        if (dispatched) await dispatched;
        else if (!this.#events.length && !this.#signal?.aborted) {
          await new Promise(resolve => { this.#wake = resolve; });
          this.#wake = null;
        }
      }
    } catch (error) {
      for (const p of this.#pieces) p.completion.reject(error);
      throw error;
    } finally {
      this.#signal?.removeEventListener('abort', onAbort);
      try { await (abortCleanup ?? this.#stopAll()); }
      finally {
        await Promise.all(this.#slots.map(slot => slot.close()));
        this.#events.length = 0;
      }
    }
  }

  #dispatchNext() {
    const pieces = this.#pieces;
    const activeRust = pieces.filter(p => p.rust).length;
    const activeCp = pieces.filter(p => p.cp).length;
    const active = activeRust + activeCp;
    const free = active < this.#width;
    const fallback = pieces.find(p => p.needs === 'fallback');
    if (fallback && free) return this.#start(fallback, 'rust');
    const firstByEdges = needs => pieces.filter(p => p.needs === needs)
      .sort((a, b) => b.job.entries - a.job.entries)[0];
    const direct = firstByEdges('direct-cp');
    const racing = pieces.find(p => p.cp && p.rust);
    if (direct && free) return this.#start(direct, 'cp');
    if (direct && racing && active === this.#width) {
      return this.#preemptRust(racing);
    }

    const waiting = firstByEdges('cp');
    const nextRust = fallback ?? pieces.find(p => p.needs === 'rust');
    if (waiting) {
      if (free) return this.#start(waiting, 'cp');
      if (racing && active === this.#width) {
        return this.#preemptRust(racing);
      }
    }

    if (nextRust && free) return this.#start(nextRust, 'rust');
    if (nextRust && racing && active === this.#width) {
      return this.#preemptRust(racing);
    }
    if (activeRust >= this.#width) return false;
    const cpOnly = pieces.filter(p => p.cp && !p.rust && !p.rustFailure)
      .sort((a, b) => a.cp.order - b.cp.order);
    const stalled = cpOnly.find(p => p.cp.stalled);
    if (stalled && active < Math.max(2, this.#cores)) {
      stalled.stallRescued = true;
      return this.#start(stalled, 'rust');
    }
    return false;
  }

  #start(p, kind) {
    if (!p.dispatched) {
      p.dispatched = true;
      p.job.onDispatch?.();
    }
    p.needs = null;
    const flight = { order: ++this.#order };
    p[kind] = flight;
    try {
      if (kind === 'cp') {
        p.cpStarted = true;
        flight.lastHeartbeatSeq = 0;
        flight.heartbeatCount = 0;
        flight.stallMs = p.job.stallMs ?? (p.job.handoffTier === 'direct-cpsat' ? 480_000 : 240_000);
        flight.handle = p.job.startCp(heartbeat => this.#enqueue(() => this.#onCpHeartbeat(p, flight, heartbeat)));
        this.#armStallTimer(flight);
      } else {
        const slot = this.#available.pop();
        flight.slot = slot;
        flight.stateBudget = p.cpStarted ? null : p.job.stateBudget;
        flight.handle = p.job.startRust(payload => slot.start(payload), flight.stateBudget);
        p.job.onRustActive?.(true);
      }
      flight.handle.promise.then(
        proof => this.#enqueue(() => this.#complete(p, kind, flight, proof)),
        error => this.#enqueue(() => this.#failed(p, kind, flight, error)),
      );
    } catch (error) {
      this.#enqueue(() => this.#failed(p, kind, flight, error));
    }
    return true;
  }

  // The stall deadline counts silence since CP started or since its last valid heartbeat.
  #armStallTimer(cp) {
    clearTimeout(cp.timer);
    cp.stalled = false;
    // A deadline that fires while a heartbeat waits in the event queue must not stall the re-armed timer.
    const timer = setTimeout(() => this.#enqueue(() => { if (cp.timer === timer) cp.stalled = true; }), cp.stallMs);
    cp.timer = timer;
  }

  #onCpHeartbeat(p, flight, heartbeat) {
    if (p.cp !== flight || !Number.isInteger(heartbeat?.seq) || heartbeat.seq <= flight.lastHeartbeatSeq
      || !HEARTBEAT_KINDS.has(heartbeat.kind)) return;
    flight.lastHeartbeatSeq = heartbeat.seq;
    flight.heartbeatCount++;
    p.job.onCpHeartbeat?.(heartbeat);
    // A started rescue keeps racing CP under the ordinary completion rules.
    if (!p.rust) this.#armStallTimer(flight);
  }

  async #preemptRust(p) {
    await this.#stop(p, 'rust');
    if (p.cp?.stalled) this.#armStallTimer(p.cp);
    return true;
  }

  async #stop(p, kind) {
    const flight = p[kind];
    if (!flight) return;
    p[kind] = null; // Ignore the stop rejection from this attempt, including after a restart.
    if (kind === 'cp') clearTimeout(flight.timer);
    if (kind === 'rust' && flight.handle) p.job.onRustActive?.(false);
    await flight.handle?.stop();
    if (flight.slot) this.#available.push(flight.slot);
  }

  #stopAll() {
    return Promise.all(this.#pieces.flatMap(p => [this.#stop(p, 'rust'), this.#stop(p, 'cp')]));
  }

  async #complete(p, kind, flight, value) {
    if (p[kind] !== flight) return;
    if (kind === 'rust' && flight.stateBudget !== null && value?.completed === false && !value.error) {
      p.job.onBudgetExhausted(value);
      // The slot already received a result: releasing this handle keeps its Worker warm.
      await this.#stop(p, 'rust');
      p.needs = 'cp';
      return;
    }
    if (!value?.completed) {
      const status = value?.status ?? (kind === 'cp' ? 'incomplete CP proof' : 'Rust optimal quality search did not complete');
      const incomplete = ['TIMEOUT', 'UNKNOWN', 'FEASIBLE', 'incomplete CP proof'].includes(status);
      return this.#failed(p, kind, flight, status, incomplete ? 'INCOMPLETE' : 'INVALID');
    }
    let result;
    try {
      if (kind === 'cp' && !value.qualityComplete) throw new Error('CP result lacks exact quality proof');
      result = p.job.validate(value);
    } catch (error) {
      return this.#failed(p, kind, flight, error, 'INVALID');
    }
    if (p.cp) p.job.onCpOutcome?.({ kind: kind === 'cp' ? 'EXACT' : 'CANCELLED_AFTER_POLICY_SETTLED' });
    await Promise.all([this.#stop(p, 'rust'), this.#stop(p, 'cp')]);
    this.#signal?.throwIfAborted();
    p.needs = 'done';
    p.job = null; // Release this matrix before a later save takes its slot.
    p.completion.resolve({ result, engine: kind === 'cp' ? 'cpsat' : 'rust', cpStarted: p.cpStarted,
      rustFailure: p.rustFailure, cpFailure: p.cpFailure, stallRescued: p.stallRescued });
  }

  async #failed(p, kind, flight, error, outcome = 'ERROR') {
    if (p[kind] !== flight) return;
    const failure = String(error);
    if (kind === 'cp') {
      p.cpFailure = failure;
      p.job.onCpOutcome?.({ kind: error?.message === 'CP-SAT quality time limit reached' ? 'TIMEOUT' : outcome, failure });
    } else p.rustFailure = failure;
    await this.#stop(p, kind);
    if (p.rustFailure !== null && p.cpFailure !== null) {
      throw new AggregateError([p.rustFailure, p.cpFailure], 'both quality solvers failed');
    }
    if (!p.cp && !p.rust) p.needs = kind === 'cp' ? 'fallback' : 'cp';
  }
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

  async #dispatch({ keys, offsets, ids, qualities, count, seedKeys, seedIds, stateBudget, anyTie, transferOwnership }, task) {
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
      payload: { keys, offsets, ids, qualities, count, seedKeys, seedIds, stateBudget, anyTie } }, buffers);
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
