import { minimumCover } from "./min-cover.mjs";
import { assertSecondaryDecomposition, inspectTrivialSecondary, createSecondarySession } from './min-cover-components.mjs';
import { solveRoutedSecondary } from './min-cover-routing.mjs';
import { decideExperimentalProbe, DEFAULT_SECONDARY_TRIAGE_POLICY } from './min-cover-triage-experiment.mjs';
import { rustQualityCoverBackend } from './primary-backend.mjs';
const FAST_EXACT_STATE_BUDGET = 100000;

export function formatExactSecondaryResult(result, { primary, requestedPrimary, requested, kernelStats }, {
    backend = rustQualityCoverBackend(primary.backend), qualityBackend, qualityDecision,
    qualitySearchedStates = result.searchedStates ?? 0,
}) {
    return {
      ...result,
      backend, cardinalityBackend: primary.backend, qualityBackend, qualityExact: true,
      primaryRequested: requestedPrimary, primaryResolved: primary.backend,
      useHiGHSRequested: requested, useHiGHSResolved: primary.backend === 'highs',
      minimumCoverKernelCases: kernelStats.cases, minimumCoverKernelSolutions: kernelStats.solutions,
      minimumCoverKernelEntries: kernelStats.entries, primarySearchedStates: primary.searchedStates ?? 0,
      qualitySearchedStates, fastProbeBudget: null, fastProbeStates: null, fastFallback: false,
      qualityDecision,
    };
}

export function formatTrivialSecondary(result, options, structure) {
    const { diagnostics } = describeSecondaryTriage(options, structure);
    return { ...formatExactSecondaryResult(result, options, {
      qualityBackend: 'original-row-proof', qualityDecision: 'trivial-exact',
    }), ...diagnostics };
}

export function solveExactSecondary(coverage, options) {
    const decomposition = options.decomposition ?? 'off';
    assertSecondaryDecomposition(decomposition);
    const { result: trivial, structure } = inspectTrivialSecondary(coverage, options.primary.count, options.qualityFor);
    if (trivial) return formatTrivialSecondary(trivial, options, structure);
    const { experiment, decision, diagnostics } = describeSecondaryTriage(options, structure);
    const attachStructure = result => ({ ...result, ...diagnostics });
    const result = solveInspectedSecondary(coverage, options, decomposition, experiment, decision);
    return result?.then ? result.then(attachStructure) : attachStructure(result);
}

function describeSecondaryTriage(options, structure) {
    const decomposition = options.decomposition ?? 'off';
    const experiment = options.experimentalTriagePolicy
      ?? (decomposition === 'off' ? DEFAULT_SECONDARY_TRIAGE_POLICY : 'baseline');
    const decision = decideExperimentalProbe(experiment, options.primaryHard, structure);
    if (experiment !== 'baseline' && decomposition !== 'off') throw new Error('triage experiment requires decomposition off');
    options.secondaryTrace?.({ name: 'structure', ...structure, ...decision });
    return { experiment, decision, diagnostics: { secondaryStructure: structure,
      ...(experiment !== 'baseline' ? { experimentalTriage: decision } : {}) } };
}

function solveInspectedSecondary(coverage, options, decomposition, experiment, decision) {
    const { solver, qualityFor, primary, primaryKeys, primaryHard, requestedPrimary, requested, kernelStats,
      integratedProbe, deferThreshold, routingProbeStates = 10000,
        routingMinComponents = 3, routingStructureFirst = false } = options;
    const trace = options.secondaryTrace;
    const emit = (name, details = {}) => trace?.({ name, ...details });
    const defer = probe => deferThreshold({ primary, primaryKeys, primaryHard, requestedPrimary,
      requested, kernelStats, integratedProbe: probe, ...(decomposition !== 'off' ? { decomposition } : {}),
       ...(decomposition === 'auto' ? { routingProbeStates, routingMinComponents, routingStructureFirst } : {}),
       ...(experiment !== 'baseline' ? { experimentalTriagePolicy: experiment, triageDecision: decision } : {}),
       ...(trace ? { secondaryTrace: trace } : {}) });

    // Automatic decomposition is opt-in; the default is off.
    if (decomposition === 'auto') {
      // A legacy probe has no routing budget/ownership metadata. Do not
      // silently discard it and repeat its work under another policy.
      if (integratedProbe != null) throw new Error('routing cannot resume a legacy integrated probe');
      if (deferThreshold) return defer(undefined);
      const routed = solveRoutedSecondary(coverage, { solver, qualityFor, count: primary.count,
        seedKeys: primaryKeys, cardinalityProven: true, probeStates: routingProbeStates,
        minComponents: routingMinComponents, structureFirst: routingStructureFirst });
      return formatExactSecondaryResult(routed, options, {
        qualityBackend: 'rust-quality-routing', qualityDecision: routed.routing.route,
      });
    }
    let session;
    const search = searchOptions => {
      if (decomposition !== 'on') return solver?.minimumCoverAtCount?.(coverage, primary.count, searchOptions);
      if (!session) session = createSecondarySession(coverage, { qualityFor, count: primary.count,
        seedKeys: searchOptions.seedKeys, cardinalityProven: true, decomposition });
      return session.run({ solver, engine: searchOptions.integrated ? 'integrated' : 'threshold',
        stateBudget: searchOptions.stateBudget ?? null });
    };

    // Ordinary fixed-K quality problems are much faster with the canonical
    // integrated BestSetSearch once K is already known. Bound that first
    // attempt so pathological quality structures can fall back to the
    // sequential-threshold exact prover without sacrificing exactness.
    if (decision.useProbe) {
      const probeBudget = decision.probeBudget ?? FAST_EXACT_STATE_BUDGET;
      emit('probe-start', { stateBudget: probeBudget, reused: integratedProbe != null });
      const integrated = integratedProbe ?? search({
        qualityFor, seedKeys: primaryKeys, stateBudget: probeBudget, integrated: true,
      });
      emit('probe-end', { completed: integrated?.completed === true, states: integrated?.searchedStates ?? null,
        seedKeys: integrated?.keys ?? null });
      if (integrated?.completed && Number.isFinite(integrated.count) && integrated.count === primary.count) {
        return formatExactSecondaryResult(integrated, options, {
          qualityBackend: 'rust-quality-integrated', qualityDecision: 'integrated-exact',
        });
      }
      if (deferThreshold) return defer(integrated);
      const sequentialSeed = integrated?.keys?.length === primary.count ? integrated.keys : primaryKeys;
      emit('threshold-start', { seedSource: sequentialSeed === primaryKeys ? 'primary' : 'probe' });
      const exact = search({
        qualityFor, seedKeys: sequentialSeed, lockedPrefix: [],
      }) ?? minimumCover(coverage, { qualityFor, solver });
      if (!Number.isFinite(exact?.count) || exact.count !== primary.count || exact.completed === false) {
        throw new Error(`fixed-count exact quality search failed for K=${primary.count}`);
      }
      const integratedProbeStates = integrated?.searchedStates ?? 0;
      return formatExactSecondaryResult({ ...exact, integratedProbeStates }, options, {
        qualityBackend: 'rust-quality-threshold-fallback', qualityDecision: 'integrated-budget-to-threshold',
        qualitySearchedStates: integratedProbeStates + (exact.searchedStates ?? 0),
      });
    }

    if (deferThreshold) return defer(undefined);
    emit('threshold-start', { seedSource: 'primary' });
    const exact = search({
      qualityFor, seedKeys: primaryKeys, lockedPrefix: [],
    }) ?? minimumCover(coverage, { qualityFor, solver });
    if (!Number.isFinite(exact?.count) || exact.count !== primary.count || exact.completed === false) {
      throw new Error(`fixed-count exact quality search failed for K=${primary.count}`);
    }
    return formatExactSecondaryResult(exact, options, {
      qualityBackend: 'rust-quality-bnb', qualityDecision: 'primary-hard-threshold-exact',
    });
}
