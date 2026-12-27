import { WasmPcSolver } from './pc-wasm-backend.mjs';
import { isCpsatSupported, assertCpsatSupported } from './cpsat-size-solver.mjs';
import { QualityBatch } from './quality-scheduler.mjs';
import { prepareQualitySolverInput, startQualityWorker } from './quality-worker-runner.mjs';
import {
  decideOptimalProbe, DEFAULT_OPTIMAL_PROBE_TUNING, normalizeQualitySolver,
  createOptimalTelemetry,
} from './cover-policy.mjs';
import {
  buildCoverResult, computeQualityVectorCsr, coverageUniverse, numericPacked, packCoverageRows,
  packNumericQualityRows, validateCoverWitnessCsr,
} from './cover-matrix.mjs';
import { compactQualityCover } from './cover-quality-reduction.mjs';
import { assertQualityProvider } from './pc-wasm-abi.mjs';

// null means no product deadline.
export const CPSAT_QUALITY_LIMIT_MS = null;
// Auto uses the bounded structural probe before scheduling the exact engines.
export async function solveOptimalQualityAsync(coverage, options) {
  const mode = normalizeQualitySolver(options.qualitySolver);
  if (!options.telemetry) {
    return runOptimalQuality(coverage, options, mode);
  }
  const started = performance.now();
  const telemetry = createOptimalTelemetry(options);
  let initialQueueMs = 0;
  const result = await runOptimalQuality(coverage, { ...options, measurement: telemetry }, mode,
    ms => { initialQueueMs = ms; });
  const finish = value => {
    if (value.qualityTrivial) telemetry.winner = value.qualityTrivial === 'empty' ? 'empty' : 'trivial';
    else if (telemetry.probe.completed) telemetry.winner = 'probe';
    else if (value.resolvedQualitySolver === 'rust-threshold') telemetry.winner = 'threshold';
    else if (value.resolvedQualitySolver === 'cpsat') telemetry.winner = 'cpsat';
    telemetry.totalMs = (options.qualityElapsedMs ?? 0) + performance.now() - started - initialQueueMs;
    return { ...value, telemetry };
  };
  return result.qualityPending ? { qualityPending: result.qualityPending.then(finish) } : finish(result);
}

async function runOptimalQuality(coverage, options, mode, recordInitialQueue) {
  const { prepared, size } = options;
  if (mode !== 'auto' || !prepared) return dispatchQuality(coverage, options, mode, recordInitialQueue);
  options.signal?.throwIfAborted();
  const { result, structure } = inspectTrivialQuality(coverage, size.count, options.qualityFor);
  if (result) return formatTrivialQuality(result, options, structure);
  const matrix = numericPacked(prepared) ?? packNumericQualityRows(prepared.cases, prepared.keys.length);
  const compact = compactQualityCover(matrix, prepared.keys, size.selected);
  const context = { ...options, originalStructure: structure };
  if (!compact) return dispatchQuality(coverage, context, mode, recordInitialQueue);
  const { sizeKeys, restore } = compact;
  if (!sizeKeys.length) {
    const fixed = restore({ keys: [], completed: true, searchedStates: 0, qualityTrivial: 'reduced' });
    return formatTrivialQuality(fixed, options, structure);
  }
  const reduced = await dispatchQuality(compact.coverage, { ...context, qualityFor: compact.qualityFor,
    size: { ...size, count: sizeKeys.length }, sizeKeys }, mode, recordInitialQueue);
  return reduced.qualityPending ? { qualityPending: reduced.qualityPending.then(restore) } : restore(reduced);
}

async function dispatchQuality(coverage, options, mode, recordInitialQueue) {
  const { solver, qualityFor, size, sizeKeys, signal = null, emitProgress } = options;
  const trace = options.qualityTrace;
  const emit = (name, details = {}) => trace?.({ name, ...details });
  signal?.throwIfAborted();
  const cpLimitMs = options.cpsatLimitMs === undefined ? CPSAT_QUALITY_LIMIT_MS : options.cpsatLimitMs;
  if (cpLimitMs !== null && (!Number.isFinite(cpLimitMs) || cpLimitMs <= 0)) throw new Error('invalid CP time limit');
  const batch = options.qualityBatch;
  const scheduleThreshold = run => {
    const submittedAt = recordInitialQueue && performance.now();
    return batch.submit({ run: (startRust, activeSignal) => {
      recordInitialQueue?.(performance.now() - submittedAt);
      return run(startRust, activeSignal);
    } });
  };
  if (mode === 'rust' || (mode === 'auto' && (!(solver instanceof WasmPcSolver) || !isCpsatSupported()))) {
    // Auto accepts any optimal tie; explicit Rust keeps lexicographically smallest IDs.
    const anyTie = mode === 'auto';
    if (!batch) return solveOptimalQuality(coverage, { ...options, anyTie });
    return solveOptimalQuality(coverage, { ...options, anyTie, deferThreshold: (_context, resume) =>
      scheduleThreshold(startRust => startRust ? resume(seedKeys => {
        const payload = prepareQualitySolverInput(coverage, qualityFor, size.count, seedKeys);
        return startRust({ ...payload, anyTie, transferOwnership: options.transferThresholdMatrix }).promise;
      }) : resume()) });
  }
  const format = (result, engine, probe = null, cpStarted = false) => {
    const probeStates = probe?.searchedStates ?? 0;
    const metadata = {
      resolvedQualitySolver: engine === 'cpsat' ? 'cpsat' : engine === 'integrated' ? 'rust-integrated' : 'rust-threshold',
      qualityOutcome: engine === 'cpsat' ? 'cpsat-proven' : engine === 'integrated' ? 'integrated-proven' : 'threshold-proven',
      qualitySearchedStates: probeStates + (result.searchedStates ?? 0),
    };
    return { ...formatOptimalQualityResult(result, options, metadata),
      ...(probe ? { integratedProbeStates: probeStates } : {}),
      qualitySolverRequested: mode, qualitySolverResolved: engine, qualityCpsatStarted: cpStarted };
  };
  if (mode !== 'auto') {
    const { result: trivial, structure } = inspectTrivialQuality(coverage, size.count, qualityFor);
    if (trivial) return formatTrivialQuality(trivial, options, structure);
    const telemetry = options.measurement;
    if (telemetry) telemetry.matrix = structure;
    const finishExplicit = (result, started, cpStarted = false) => {
      if (telemetry) {
        const ms = performance.now() - started;
        const states = result.searchedStates ?? null;
        if (mode === 'threshold') Object.assign(telemetry.threshold, { started: true, completed: true, seedSource: 'size', states, ms });
        if (mode === 'cpsat') Object.assign(telemetry.cpsat, {
          started: true, seedSource: 'size', outcome: 'EXACT', ms,
          deterministicTime: result.deterministicTime ?? null,
          retries: result.retryCount ?? null, retriedStages: result.retriedStages ?? null,
          maxStageDeterministicTime: result.maxStageDeterministicTime ?? null,
        });
      }
      return { ...format(result, mode, null, cpStarted), qualityStructure: structure };
    };
    if (batch && mode === 'threshold') {
      return scheduleThreshold(async (startRust, activeSignal) => {
        const started = telemetry && performance.now();
        if (!startRust) {
          const { result } = await solveExplicitQuality(coverage, { ...options, signal: activeSignal }, { mode, cpLimitMs, emit });
          return finishExplicit(result, started);
        }
        emitProgress?.('quality-solve');
        const payload = prepareQualitySolverInput(coverage, qualityFor, size.count, sizeKeys);
        const result = validateCoverWitnessCsr(payload, await startRust(payload).promise);
        return finishExplicit(result, started);
      });
    }
    const started = telemetry && performance.now();
    const { result, cpStarted } = await solveExplicitQuality(coverage, options, { mode, cpLimitMs, emit });
    return finishExplicit(result, started, cpStarted);
  }
  return solveOptimalQuality(coverage, { ...options, deferThreshold: (context, _resume, structure) =>
    scheduleAuto(context, structure) });

  function scheduleAuto(context, structure) {
    const probe = context.integratedProbe;
    const useProbeSeed = probe?.keys?.length === size.count;
    const seedKeys = useProbeSeed ? probe.keys : sizeKeys;
    const seedSource = useProbeSeed ? 'probe' : 'size';
    let payload;
    const getPayload = () => payload ??= prepareQualitySolverInput(coverage, qualityFor, size.count, seedKeys);
    const submittedAt = recordInitialQueue && performance.now();
    const { measurement: telemetry } = options;
    let dispatchedAt, startedAt, cpMs = 0;
    const job = {
      entries: structure?.entries ?? 0,
      budgets: options.qualityTuning?.serialBudgets,
      startRust(post, stateBudget) {
        if (telemetry) {
          startedAt = performance.now();
          Object.assign(telemetry.threshold, { started: true, seedSource });
        }
        emit('threshold-worker-start', { seedSource, seedKeys, stateBudget });
        return post({ ...getPayload(), anyTie: true, stateBudget });
      },
      startCp(activeSignal, deterministicLimit, resume) {
        if (telemetry || cpLimitMs !== null) startedAt = performance.now();
        const limitMs = cpLimitMs === null ? null : cpLimitMs - cpMs;
        emit('cp-start', { limitMs, deterministicLimit, resumed: !!resume });
        if (telemetry) Object.assign(telemetry.cpsat, { started: true, seedSource });
        if (limitMs !== null && limitMs <= 0) throw new Error('CP-SAT quality time limit reached');
        return startQualityWorker('cpsat', { ...getPayload(), anyTie: true, minimumProven: true,
          reduced: !!options.originalStructure, deterministicLimit, resume },
          { limitMs, signal: activeSignal, createWorker: options.createQualityWorker });
      },
      validate: value => validateCoverWitnessCsr(getPayload(), value),
      onDispatch: trace || telemetry || emitProgress ? () => {
        emitProgress?.('quality-solve');
        if (trace || telemetry) {
          dispatchedAt = performance.now();
          recordInitialQueue?.(dispatchedAt - submittedAt);
        }
      } : undefined,
      onStep(step, value, outcome) {
        if (step === 1 || step === 3) {
          if (!telemetry) return;
          const rust = telemetry.threshold;
          rust.ms = (rust.ms ?? 0) + performance.now() - startedAt;
          if (value) rust.states = (rust.states ?? 0) + value.searchedStates;
          rust.budgetExhausted ||= outcome === 'BUDGET';
          rust.completed = outcome === 'EXACT';
          return;
        }
        if (telemetry || cpLimitMs !== null) cpMs += performance.now() - startedAt;
        emit('cp-end', { kind: outcome });
        if (!telemetry) return;
        const cp = telemetry.cpsat;
        cp.outcome = outcome;
        cp.ms = cpMs;
        if (value?.deterministicTime != null) cp.deterministicTime = (cp.deterministicTime ?? 0) + value.deterministicTime;
      },
    };
    if (batch) {
      const { qualityPending } = batch.submitAuto(job);
      return { qualityPending: qualityPending.then(formatWinner) };
    }
    const scheduler = new QualityBatch(1, signal);
    const { qualityPending } = scheduler.submitAuto(job);
    return scheduler.finish().then(() => qualityPending).then(formatWinner);

    function formatWinner({ result, engine, step, cpFailure, rustFailure }) {
      const cpStarted = step !== 1;
      const thresholdWon = engine === 'rust';
      const winnerStates = result.searchedStates ?? null;
      if (telemetry && engine === 'cpsat') Object.assign(telemetry.cpsat, {
        retries: result.retryCount ?? null, retriedStages: result.retriedStages ?? null,
        maxStageDeterministicTime: result.maxStageDeterministicTime ?? null,
      });
      if (trace) emit('engines-reaped', { winner: engine, cpStarted, cpFailure, winnerStates, ms: performance.now() - dispatchedAt });
      if (telemetry) telemetry.step = step;
      return { ...format(result, thresholdWon ? 'threshold' : 'cpsat', probe, cpStarted),
        ...(rustFailure ? { qualityRustFailure: rustFailure } : {}),
        ...(cpFailure ? { qualityCpsatFailure: cpFailure } : {}) };
    }
  }
}

async function solveExplicitQuality(coverage, options, { mode, cpLimitMs, emit }) {
  const { solver, qualityFor, size, sizeKeys, signal } = options;
  options.emitProgress?.('quality-solve');
  if (mode !== 'cpsat') {
    const result = solver?.solveQualityAtSize?.(coverage, size.count,
      { qualityFor, seedKeys: sizeKeys, integrated: mode === 'integrated' });
    const payload = prepareQualitySolverInput(coverage, qualityFor, size.count, sizeKeys);
    return { result: validateCoverWitnessCsr(payload, result) };
  }

  assertCpsatSupported('qualitySolver');
  const payload = prepareQualitySolverInput(coverage, qualityFor, size.count, sizeKeys);
  emit('cp-start', { limitMs: cpLimitMs, explicit: true });
  const { anyTie = true } = options;
  const engine = startQualityWorker('cpsat', { ...payload, anyTie, minimumProven: true },
    { limitMs: cpLimitMs, signal, createWorker: options.createQualityWorker });
  let result;
  try {
    const proof = await engine.promise;
    if (!proof?.completed || !proof.qualityComplete) throw new Error('CP-SAT did not prove exact quality within its limit');
    if (!anyTie && !proof.tieComplete) throw new Error('CP-SAT did not prove the requested stable IDs');
    result = validateCoverWitnessCsr(payload, proof);
  } finally { await engine.stop(); }
  emit('cp-end', { kind: 'EXACT', explicit: true });
  return { result, cpStarted: true };
}

function formatOptimalQualityResult(result, options, {
  resolvedQualitySolver, qualityOutcome,
  qualitySearchedStates = result.searchedStates ?? 0,
}) {
  return buildCoverResult(result, {
    resolvedQualitySolver,
    qualitySearchedStates, integratedBudget: null, integratedStates: null, fellBack: false,
    qualityOutcome,
  }, options);
}

function formatTrivialQuality(result, options, structure) {
  describeOptimalProbe(options, structure);
  return { ...formatOptimalQualityResult(result, options, {
    resolvedQualitySolver: 'trivial', qualityOutcome: 'trivial',
  }), qualityStructure: structure };
}

export function solveOptimalQuality(coverage, options) {
  // The staged Auto path has already checked trivial covers and fixed all singletons.
  const { result: trivial, structure } = options.originalStructure
    ? { structure: options.originalStructure }
    : inspectTrivialQuality(coverage, options.size.count, options.qualityFor);
  if (trivial) return formatTrivialQuality(trivial, options, structure);
  const decision = describeOptimalProbe(options, structure);
  const attachStructure = result => result.qualityPending
    ? { qualityPending: result.qualityPending.then(value => ({ ...value, qualityStructure: structure })) }
    : { ...result, qualityStructure: structure };
  const result = solveInspectedQuality(coverage, options, decision, structure);
  return result?.then ? result.then(attachStructure) : attachStructure(result);
}

function describeOptimalProbe(options, structure) {
  const tuning = { ...DEFAULT_OPTIMAL_PROBE_TUNING, ...options.qualityTuning };
  const decision = options.triageDecision ?? decideOptimalProbe(options.hardKernel, structure, tuning, tuning.probeBudget);
  if (options.measurement && structure) {
    options.measurement.matrix = structure;
  }
  options.qualityTrace?.({ name: 'structure', ...structure, ...decision });
  return decision;
}

function solveInspectedQuality(coverage, options, decision, structure) {
  const { solver, qualityFor, size, sizeKeys, hardKernel, requestedSizeSolver, kernelStats,
    integratedProbe, deferThreshold } = options;
  const { qualityTrace: trace, measurement: telemetry } = options;
  if (telemetry) telemetry.probe.budget = decision.probeBudget;
  const emit = (name, details = {}) => trace?.({ name, ...details });
  const defer = probe => deferThreshold({ size, sizeKeys, hardKernel, requestedSizeSolver,
    kernelStats, integratedProbe: probe,
    triageDecision: decision,
    qualityTuning: options.qualityTuning,
    telemetry: options.telemetry,
    ...(telemetry ? { measurement: telemetry } : {}) }, execute => threshold(probe, execute), structure);

  const search = searchOptions => solver?.solveQualityAtSize?.(coverage, size.count, searchOptions);

  // Ordinary fixed-K quality problems are much faster with the canonical
  // integrated BestSetSearch once K is already known. Bound that first
  // attempt so pathological quality structures can fall back to the
  // sequential-threshold exact prover without sacrificing exactness.
  if (decision.useProbe) {
    const { probeBudget } = decision;
    emit('probe-start', { stateBudget: probeBudget, reused: integratedProbe != null });
    if (integratedProbe == null) options.emitProgress?.('quality-probe');
    const started = (trace || telemetry) && performance.now();
    const integrated = integratedProbe ?? search({
      qualityFor, seedKeys: sizeKeys, stateBudget: probeBudget, integrated: true,
    });
    if (trace || telemetry) {
      const ms = integratedProbe && telemetry?.probe.used ? telemetry.probe.ms : performance.now() - started;
      const measurement = { completed: integrated?.completed === true, states: integrated?.searchedStates ?? null, ms };
      if (telemetry) telemetry.probe = { used: true, budget: probeBudget, ...measurement };
      emit('probe-end', { ...measurement, seedKeys: integrated?.keys ?? null });
    }
    if (integrated?.completed && Number.isFinite(integrated.count) && integrated.count === size.count) {
      return formatOptimalQualityResult(integrated, options, {
        resolvedQualitySolver: 'rust-integrated', qualityOutcome: 'integrated-proven',
      });
    }
    if (deferThreshold) return defer(integrated);
    return threshold(integrated);
  }

  if (deferThreshold) return defer(undefined);
  return threshold(null);

  function threshold(probe, execute) {
    const seedKeys = probe?.keys?.length === size.count ? probe.keys : sizeKeys;
    const seedSource = seedKeys === sizeKeys ? 'size' : 'probe';
    if (telemetry) telemetry.threshold.seedSource = seedSource;
    emit('threshold-start', { seedSource });
    options.emitProgress?.('quality-solve');
    const started = (trace || telemetry) && performance.now();
    const exact = execute ? execute(seedKeys) :
      search({ qualityFor, seedKeys, lockedPrefix: [],
        ...(options.anyTie === true ? { anyTie: true } : {}) })
      ?? solver?.solveCover?.(coverage, { qualityFor });
    const finish = exact => finishThreshold(exact, probe, started);
    return exact?.then ? exact.then(finish) : finish(exact);
  }

  function finishThreshold(exact, probe, started) {
    if (!Number.isFinite(exact?.count) || exact.count !== size.count || exact.completed === false) {
      throw new Error(`fixed-count exact quality search failed for K=${size.count}`);
    }
    if (trace || telemetry) {
      const measurement = { completed: true, states: exact.searchedStates ?? null, ms: performance.now() - started };
      emit('threshold-end', measurement);
      if (telemetry) Object.assign(telemetry.threshold, { started: true, ...measurement });
    }
    if (!decision.useProbe) return formatOptimalQualityResult(exact, options, {
      resolvedQualitySolver: 'rust-threshold',
      qualityOutcome: 'threshold-proven',
    });
    const integratedProbeStates = probe?.searchedStates ?? 0;
    return formatOptimalQualityResult({ ...exact, integratedProbeStates }, options, {
      resolvedQualitySolver: 'rust-threshold', qualityOutcome: 'threshold-proven',
      qualitySearchedStates: integratedProbeStates + (exact.searchedStates ?? 0),
    });
  }
}

// Only original singleton rows certify mandatory candidates. A size kernel
// can acquire singleton rows after dominance, which is not this proof.
export function inspectTrivialQuality(coverage, count, qualityFor) {
  assertQualityProvider(qualityFor);
  if (qualityFor === null) throw new Error('optimal quality search requires a quality provider');
  const universe = coverageUniverse(coverage);
  const { keys, keyIndex, rawCases } = universe;
  if (!Number.isInteger(count) || count < 0 || count > keys.length) return { result: null, structure: null };
  const packed = numericPacked(rawCases);
  let entryCount = packed?.entryCount ?? null;
  const summarize = forcedCount => Object.freeze({
    candidates: keys.length, coverSize: count, rows: rawCases.length, entries: entryCount,
    forcedCandidates: forcedCount,
    unforcedSlots: forcedCount === null ? null : count - forcedCount,
    unforcedCandidates: forcedCount === null ? null : keys.length - forcedCount,
  });
  if (!rawCases.length) return {
    result: count === 0
      ? { count: 0, keys: [], qualityVector: [], searchedStates: 0, completed: true, qualityTrivial: 'empty' }
      : null,
    structure: Object.freeze({ ...summarize(0), entries: 0 }),
  };
  let selected;
  let reason;
  let forcedCount = null;
  if (count === keys.length) {
    selected = new Set(keys.map((_, id) => id));
    reason = 'all-candidates';
  } else {
    selected = new Set();
    if (!packed) entryCount = 0;
    for (let row = 0; row < rawCases.length; row++) {
      if (packed) {
        const start = packed.offsets[row], end = packed.offsets[row + 1];
        if (start === end) return { result: null, structure: null };
        const first = packed.ids[start];
        let singleton = true;
        for (let e = start + 1; e < end; e++) {
          if (packed.ids[e] !== first) { singleton = false; break; }
        }
        if (singleton) selected.add(first);
      } else {
        entryCount += rawCases[row].row.length;
        if (rawCases[row].row.length === 1) selected.add(keyIndex.get(rawCases[row].row[0]));
      }
    }
    forcedCount = selected.size;
    if (selected.size !== count) return { result: null, structure: summarize(forcedCount) };
    reason = 'original-singletons';
  }
  const matrix = packed ?? packCoverageRows(rawCases, keyIndex, qualityFor);
  entryCount = matrix.entryCount;
  // |F| == K alone is insufficient without a feasible seed / coverage check.
  const qualityVector = computeQualityVectorCsr(matrix, selected);
  if (!qualityVector) return { result: null, structure: summarize(forcedCount) };
  // The all-candidates shortcut did not inspect singletons. Report unknown F,
  // rather than claiming every selected candidate was forced by an original row.
  return { result: { count, keys: [...selected].sort((a, b) => a - b).map(id => keys[id]),
    qualityVector, searchedStates: 0,
    completed: true, qualityTrivial: reason }, structure: summarize(forcedCount) };
}
