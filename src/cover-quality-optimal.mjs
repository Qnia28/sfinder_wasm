import { WasmPcSolver } from './pc-wasm-backend.mjs';
import { isCpsatSupported, assertCpsatSupported } from './cpsat-size-solver.mjs';
import { QualityScheduler } from './quality-scheduler.mjs';
import { prepareQualitySolverInput, startQualityWorker } from './quality-worker-runner.mjs';
import {
  decideOptimalProbe, DEFAULT_OPTIMAL_PROBE_TUNING, normalizeQualitySolver,
  resolveCpsatHandoff, createOptimalTelemetry,
} from './cover-policy.mjs';
import { buildCoverResult, computeQualityVectorCsr, coverageUniverse, numericPacked, packCoverageRows, validateCoverWitnessCsr } from './cover-matrix.mjs';
import { assertQualityProvider } from './pc-wasm-abi.mjs';

// null means no product deadline.
export const CPSAT_QUALITY_LIMIT_MS = null;
// Auto uses the bounded structural probe before scheduling the exact engines.
// Keep the research policy outside options so deferred Worker jobs never carry it.
export async function solveOptimalQualityAsync(coverage, options, triage) {
  const mode = normalizeQualitySolver(options.qualitySolver);
  if (!options.telemetry) {
    return runOptimalQuality(coverage, options, triage, mode);
  }
  const started = performance.now();
  const telemetry = createOptimalTelemetry(options);
  let initialQueueMs = 0;
  const result = await runOptimalQuality(coverage, { ...options, measurement: telemetry }, triage, mode,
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

async function runOptimalQuality(coverage, options, triage, mode, recordInitialQueue) {
  const { solver, qualityFor, size, sizeKeys, signal = null, emitProgress } = options;
  const trace = options.qualityTrace;
  const emit = (name, details = {}) => trace?.({ name, ...details });
  if (triage?.reportExperimental && mode !== 'auto' && mode !== 'rust') {
    throw new Error('experimental triage only supports Auto/Rust policy');
  }
  signal?.throwIfAborted();
  const cpLimitMs = options.cpsatLimitMs === undefined ? CPSAT_QUALITY_LIMIT_MS : options.cpsatLimitMs;
  if (cpLimitMs !== null && (!Number.isFinite(cpLimitMs) || cpLimitMs <= 0)) throw new Error('invalid CP time limit');
  const batch = options.qualityBatch;
  const scheduleThreshold = (structure, run) => {
    const submittedAt = recordInitialQueue && performance.now();
    return batch.submit({ hardKernel: options.hardKernel, unforcedSlots: structure?.unforcedSlots ?? 0,
      entries: structure?.entries ?? 0, run: (startRust, activeSignal) => {
      recordInitialQueue?.(performance.now() - submittedAt);
      return run(startRust, activeSignal);
    } });
  };
  if (mode === 'rust' || (mode === 'auto' && (!(solver instanceof WasmPcSolver) || !isCpsatSupported()))) {
    // Auto accepts any optimal tie; explicit Rust keeps lexicographically smallest IDs.
    const anyTie = mode === 'auto';
    if (!batch) return solveOptimalQuality(coverage, { ...options, anyTie }, triage);
    return solveOptimalQuality(coverage, { ...options, anyTie, deferThreshold: (_context, resume, structure) =>
      scheduleThreshold(structure, startRust => startRust ? resume(seedKeys => {
        const payload = prepareQualitySolverInput(coverage, qualityFor, size.count, seedKeys);
        return startRust({ ...payload, anyTie, transferOwnership: options.transferThresholdMatrix }).promise;
      }) : resume()) }, triage);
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
    if (trivial) return formatTrivialQuality(trivial, options, structure, triage);
    const telemetry = options.measurement;
    if (telemetry) telemetry.matrix = structure;
    const finishExplicit = (result, started, cpStarted = false) => {
      if (telemetry) {
        const ms = performance.now() - started;
        const states = result.searchedStates ?? null;
        if (mode === 'threshold') Object.assign(telemetry.threshold, { started: true, completed: true, seedSource: 'size', states, ms });
        if (mode === 'cpsat') Object.assign(telemetry.cpsat, {
          started: true, seedSource: 'size', outcome: 'EXACT', ms,
          retries: result.retryCount ?? null, retriedStages: result.retriedStages ?? null,
          maxStageDeterministicTime: result.maxStageDeterministicTime ?? null,
        });
      }
      return { ...format(result, mode, null, cpStarted), qualityStructure: structure };
    };
    if (batch && mode === 'threshold') {
      return scheduleThreshold(structure, async (startRust, activeSignal) => {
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
    scheduleAuto(context, structure) }, triage);

  function scheduleAuto(context, structure) {
    const probe = context.integratedProbe;
    const useProbeSeed = probe?.keys?.length === size.count;
    const seedKeys = useProbeSeed ? probe.keys : sizeKeys;
    const seedSource = useProbeSeed ? 'probe' : 'size';
    let payload;
    const getPayload = () => payload ??= prepareQualitySolverInput(coverage, qualityFor, size.count, seedKeys);
    const { tier: handoffTier, stateBudget } = resolveCpsatHandoff(options.hardKernel, structure);
    const directCpsat = stateBudget === 0;
    const submittedAt = recordInitialQueue && performance.now();
    const { measurement: telemetry } = options;
    let dispatchedAt, cpStartedAt, rustStartedAt, rustMs = null, exhaustedStates;
    if (telemetry) {
      telemetry.cpsat.handoffTier = handoffTier;
      telemetry.threshold.stateBudget = stateBudget;
    }
    const job = {
      entries: structure?.entries ?? 0, handoffTier, directCpsat, stateBudget,
      startRust(post, rustStateBudget) {
        if (telemetry) {
          telemetry.threshold.seedSource = seedSource;
          if (rustStateBudget !== null) telemetry.threshold.stateBudget = rustStateBudget;
        }
        emit('threshold-worker-start', {
          seedSource, seedKeys, stateBudget: rustStateBudget, cpLimitMs,
        });
        return post({ ...getPayload(), stateBudget: rustStateBudget, anyTie: true });
      },
      onBudgetExhausted(value) {
        exhaustedStates = value.searchedStates ?? null;
      },
      startCp(onHeartbeat) {
        emit('cp-start', { limitMs: cpLimitMs });
        if (telemetry) {
          cpStartedAt = performance.now();
          telemetry.cpsat.started = true;
          telemetry.cpsat.seedSource = seedSource;
        }
        return startQualityWorker('cpsat', { ...getPayload(), anyTie: true },
          { limitMs: cpLimitMs, signal, createWorker: options.createQualityWorker, onHeartbeat });
      },
      validate: value => validateCoverWitnessCsr(getPayload(), value),
      onDispatch: trace || telemetry || emitProgress ? () => {
        emitProgress?.('quality-solve');
        if (trace || telemetry) {
          dispatchedAt = performance.now();
          recordInitialQueue?.(dispatchedAt - submittedAt);
        }
      } : undefined,
      ...(trace || telemetry ? {
        onCpOutcome(outcome) {
          emit('cp-end', outcome);
          if (telemetry) {
            telemetry.cpsat.outcome = outcome.kind;
            telemetry.cpsat.ms = performance.now() - cpStartedAt;
          }
        },
      } : {}),
      ...(telemetry ? {
        onRustActive(active) {
          if (active) {
            rustStartedAt = performance.now();
            rustMs ??= 0;
          } else {
            rustMs += performance.now() - rustStartedAt;
          }
        },
      } : {}),
    };
    if (batch) {
      const { qualityPending } = batch.submitAuto(job);
      return { qualityPending: qualityPending.then(formatWinner) };
    }
    const scheduler = new QualityScheduler('auto', signal);
    const { qualityPending } = scheduler.submit(job);
    return scheduler.finish().then(() => qualityPending).then(formatWinner);

    function formatWinner({ result, engine, cpStarted, cpFailure, rustFailure, stallRescued }) {
      const thresholdWon = engine === 'rust';
      const winnerStates = result.searchedStates ?? null;
      const budgetExhausted = exhaustedStates !== undefined;
      if (telemetry && engine === 'cpsat') Object.assign(telemetry.cpsat, {
        retries: result.retryCount ?? null, retriedStages: result.retriedStages ?? null,
        maxStageDeterministicTime: result.maxStageDeterministicTime ?? null,
      });
      if (trace) emit('engines-reaped', { winner: engine, cpStarted, cpFailure, winnerStates, ms: performance.now() - dispatchedAt });
      if (telemetry) Object.assign(telemetry.threshold, {
        started: rustMs !== null, completed: thresholdWon, budgetExhausted, ms: rustMs,
        states: budgetExhausted ? exhaustedStates : thresholdWon ? winnerStates : null,
        stallRescued,
      });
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
  const engine = startQualityWorker('cpsat', { ...payload, anyTie },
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

function formatTrivialQuality(result, options, structure, triage) {
  const { diagnostics } = describeOptimalProbe(options, structure, triage);
  return { ...formatOptimalQualityResult(result, options, {
    resolvedQualitySolver: 'trivial', qualityOutcome: 'trivial',
  }), ...diagnostics };
}

export function solveOptimalQuality(coverage, options, triage) {
  const { result: trivial, structure } = inspectTrivialQuality(coverage, options.size.count, options.qualityFor);
  if (trivial) return formatTrivialQuality(trivial, options, structure, triage);
  const { decision, diagnostics } = describeOptimalProbe(options, structure, triage);
  const attachStructure = result => result.qualityPending
    ? { qualityPending: result.qualityPending.then(value => ({ ...value, ...diagnostics })) }
    : { ...result, ...diagnostics };
  const result = solveInspectedQuality(coverage, options, decision, diagnostics.experimentalTriage, structure);
  return result?.then ? result.then(attachStructure) : attachStructure(result);
}

function describeOptimalProbe(options, structure, triage) {
  const decideProbe = triage?.decideProbe ?? decideOptimalProbe;
  const tuning = { ...DEFAULT_OPTIMAL_PROBE_TUNING, ...options.qualityTuning };
  const decision = options.triageDecision ?? decideProbe(options.hardKernel, structure, tuning, tuning.probeBudget);
  if (options.measurement && structure) {
    options.measurement.matrix = structure;
  }
  options.qualityTrace?.({ name: 'structure', ...structure, ...decision });
  return { decision, diagnostics: { qualityStructure: structure,
    ...(triage?.reportExperimental ? { experimentalTriage: decision } : {}) } };
}

function solveInspectedQuality(coverage, options, decision, experimentalTriage, structure) {
  const { solver, qualityFor, size, sizeKeys, hardKernel, requestedSizeSolver, kernelStats,
    integratedProbe, deferThreshold } = options;
  const { qualityTrace: trace, measurement: telemetry } = options;
  if (telemetry) telemetry.probe.budget = decision.probeBudget;
  const emit = (name, details = {}) => trace?.({ name, ...details });
  const defer = probe => deferThreshold({ size, sizeKeys, hardKernel, requestedSizeSolver,
    kernelStats, integratedProbe: probe,
    triageDecision: decision,
    ...(experimentalTriage ? { experimentalTriagePolicy: experimentalTriage.policy } : {}),
    qualityTuning: options.qualityTuning,
    telemetry: options.telemetry,
    ...(telemetry ? { measurement: telemetry } : {}) }, execute => threshold(probe, execute), structure);

  const search = searchOptions => solver?.solveQualityAtSize?.(coverage, size.count, searchOptions);

  // Ordinary fixed-K quality problems are much faster with the canonical
  // integrated BestSetSearch once K is already known. Bound that first
  // attempt so pathological quality structures can fall back to the
  // sequential-threshold exact prover without sacrificing exactness.
  if (decision.useProbe) {
    const probeBudget = decision.probeBudget ?? DEFAULT_OPTIMAL_PROBE_TUNING.probeFullBudget;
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
