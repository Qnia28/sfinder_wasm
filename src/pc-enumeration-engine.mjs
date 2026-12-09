import { shouldUsePatternBackend, EXISTENCE_PROBE, chooseExistenceBackend } from "./pc-routing-policy.mjs";

export function solveQueuesExistence({ board, queues, solver, useHold = true }) {
  const { uniqueQueues, remap, hasDuplicates } = dedupeQueues(queues);
  const patternAvailable = typeof solver.canPcPatternMany === "function";
  let usePattern = shouldUsePatternBackend({
    profile: "existence",
    height: solver.height,
    caseCount: uniqueQueues.length,
    available: patternAvailable,
  });
  const scalarMany = typeof solver.canPcManyScalar === "function"
    ? solver.canPcManyScalar.bind(solver)
    : null;
  const known = new Map();
  const probeEligible = patternAvailable && scalarMany && typeof solver.probeCanPc === "function"
    && solver.height > 4 && uniqueQueues.length >= 64 && !usePattern;
  if (probeEligible) {
    const multisetCount = new Set(uniqueQueues.map((queue) => [...queue].sort().join(''))).size;
    const probes = [];
    let seed = 41357;
    // Sample across the entire input, including distinct prefixes in sorted
    // bag permutations. Successful/failed completed probes are reused below.
    for (let i = 0; i < EXISTENCE_PROBE.samples; i += 1) {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      const index = Math.floor((i + seed / 0x100000000) * uniqueQueues.length / EXISTENCE_PROBE.samples);
      const probe = solver.probeCanPc(board, uniqueQueues[index], useHold, EXISTENCE_PROBE.nodesPerQueue);
      probes.push(probe);
      if (probe.completed) known.set(index, probe.value);
      if (!probe.completed) break;
    }
    usePattern = chooseExistenceBackend({ height: solver.height, caseCount: uniqueQueues.length,
      multisetCount, probes, fallback: usePattern });
  }
  const pending = [], indices = [];
  const results = new Array(uniqueQueues.length);
  for (let i = 0; i < uniqueQueues.length; i += 1) {
    if (known.has(i)) results[i] = known.get(i);
    else { pending.push(uniqueQueues[i]); indices.push(i); }
  }
  const remaining = !pending.length ? [] : usePattern
    ? solver.canPcPatternMany(board, pending, useHold)
    : scalarMany ? scalarMany(board, pending, useHold)
      : pending.map((queue) => solver.canPc(board, queue, useHold));
  for (let i = 0; i < indices.length; i += 1) results[indices[i]] = remaining[i];
  return hasDuplicates ? Array.from(remap, (id) => results[id]) : results;
}

export function enumerateQueuesCached({ board, queues, solver, useHold = true }) {
  return mapQueuesCached(queues, (queue) => solver.enumeratePc(board, queue, useHold));
}

export function canUsePatternEnumeration({ cases, solver }) {
  return shouldUsePatternBackend({
    profile: "full",
    height: solver.height,
    caseCount: cases.length,
    available: typeof solver.enumeratePcPatternCompact === "function",
  });
}

export function visitCaseSolutions({
  board,
  cases,
  solver,
  useHold = true,
  visit = null,
  collectByKey = true,
  trackCaseSolutions = true,
}) {
  const caseHasSolution = trackCaseSolutions ? new Uint8Array(cases.length) : null;
  const byKey = collectByKey ? new Map() : null;
  const queues = cases.map((entry) => entry.queue);
  const rows = enumerateQueuesCached({ board, queues, solver, useHold });

  for (let caseIndex = 0; caseIndex < cases.length; caseIndex += 1) {
    const entry = cases[caseIndex];
    const solutions = rows[caseIndex];
    if (caseHasSolution && solutions.length > 0) caseHasSolution[caseIndex] = 1;
    for (const solution of solutions) {
      if (byKey) byKey.set(solution.key, solution);
      if (visit) visit(entry, caseIndex, solution, solution.orderCount);
    }
  }
  return { mode: "scalar", caseHasSolution, byKey };
}

export function mapQueuesCached(queues, calculate) {
  const cache = new Map();
  return queues.map((queue) => {
    if (!cache.has(queue)) cache.set(queue, calculate(queue));
    return cache.get(queue);
  });
}

function dedupeQueues(queues) {
  const uniqueQueues = [];
  const indexByQueue = new Map();
  const remap = new Uint32Array(queues.length);
  let hasDuplicates = false;

  for (let index = 0; index < queues.length; index += 1) {
    const queue = queues[index];
    let id = indexByQueue.get(queue);
    if (id === undefined) {
      id = uniqueQueues.length;
      indexByQueue.set(queue, id);
      uniqueQueues.push(queue);
    } else {
      hasDuplicates = true;
    }
    remap[index] = id;
  }

  return { uniqueQueues, remap, hasDuplicates };
}
