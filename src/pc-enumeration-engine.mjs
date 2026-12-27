import { shouldUsePatternBackend, EXISTENCE_PROBE, chooseExistenceBackend } from "./pc-routing-policy.mjs";
import { popcount } from "./board.mjs";
import { PatternSearchLimitError, RUST_PIECE_ORDER } from "./pc-wasm-abi.mjs";

export function createChanceSearch(remaining = 6_000_000_000) {
  return { remaining, failedAt: Infinity, error: null };
}

function charge(search, work) {
  search.remaining -= work;
  if (search.error && search.remaining <= 0) throw search.error;
}

export function solveQueuesExistence({ board, queues, solver, useHold = true }, search = createChanceSearch()) {
  const { uniqueQueues, remap, hasDuplicates } = dedupeQueues(queues);
  let usePattern = shouldUsePatternBackend({
    profile: "existence",
    height: solver.height,
    caseCount: uniqueQueues.length,
  });
  const known = new Map();
  if (solver.height > 4 && uniqueQueues.length >= 64 && !usePattern) {
    const multisetCount = new Set(uniqueQueues.map((queue) => [...queue].sort().join(''))).size;
    const probes = [];
    let seed = 41357;
    // Sample across the entire input, including distinct prefixes in sorted
    // bag permutations. Successful/failed completed probes are reused below.
    for (let i = 0; i < EXISTENCE_PROBE.samples; i += 1) {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      const index = Math.floor((i + seed / 0x100000000) * uniqueQueues.length / EXISTENCE_PROBE.samples);
      const budget = search.error ? Math.min(search.remaining, EXISTENCE_PROBE.nodesPerQueue) : EXISTENCE_PROBE.nodesPerQueue;
      const probe = solver.probeCanPc(board, uniqueQueues[index], useHold, budget);
      charge(search, probe.nodes);
      probes.push(probe);
      if (probe.completed) known.set(index, probe.value);
      if (!probe.completed) break;
    }
    usePattern = chooseExistenceBackend({ caseCount: uniqueQueues.length,
      multisetCount, probes, fallback: usePattern });
  }
  const pending = [], indices = [];
  const results = new Array(uniqueQueues.length);
  for (let i = 0; i < uniqueQueues.length; i += 1) {
    if (known.has(i)) results[i] = known.get(i);
    else { pending.push(uniqueQueues[i]); indices.push(i); }
  }
  const remaining = pending.length ? solvePending(board, pending, solver, useHold, usePattern, search) : [];
  for (let i = 0; i < indices.length; i += 1) results[indices[i]] = remaining[i];
  return hasDuplicates ? Array.from(remap, (id) => results[id]) : results;
}

function solvePending(board, queues, solver, useHold, usePattern, search) {
  if (!usePattern && search.error) {
    return queues.map(queue => {
      const probe = solver.probeCanPc(board, queue, useHold, search.remaining);
      charge(search, probe.nodes);
      if (!probe.completed) throw search.error;
      return probe.value;
    });
  }
  const pieces = (solver.height * 10 - popcount(board)) / 4;
  if (pieces < search.failedAt) {
    const before = solver.nodeCount();
    let solved;
    try {
      solved = usePattern ? solver.canPcPatternMany(board, queues, useHold)
        : solver.canPcManyScalar(board, queues, useHold);
    } catch (error) {
      if (!(error instanceof PatternSearchLimitError)) throw error;
      search.error ??= error;
      search.failedAt = pieces;
    }
    charge(search, (solver.nodeCount() - before) * (usePattern ? 5 : 1));
    if (solved) return solved;
  }
  return splitFirstPlacements(board, queues, solver, useHold, search);
}

function splitFirstPlacements(board, queues, solver, useHold, search) {
  const boards = Array.from(RUST_PIECE_ORDER, (_, piece) => solver.firstBoards(board, piece));
  const rounds = Math.max(...boards.map(list => list.length));
  const solved = new Array(queues.length).fill(false);
  let open = queues.map((_, i) => i);
  for (let n = 0; n < rounds && open.length; n++) {
    for (let p = 0; p < boards.length && open.length; p++) {
      if (n >= boards[p].length) continue;
      const piece = RUST_PIECE_ORDER[p];
      const rest = [], indices = [];
      for (const i of open) {
        const q = queues[i];
        // A held first piece has the same continuations as an empty Hold with that piece up front.
        const r = q[0] === piece ? q.slice(1) : useHold && q[1] === piece ? q[0] + q.slice(2) : null;
        if (r !== null) {
          rest.push(r);
          indices.push(i);
        }
      }
      if (!rest.length) continue;
      const result = solveQueuesExistence({ board: boards[p][n], queues: rest, solver, useHold }, search);
      for (let i = 0; i < indices.length; i++) if (result[i]) solved[indices[i]] = true;
      open = open.filter(i => !solved[i]);
    }
  }
  return solved;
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
