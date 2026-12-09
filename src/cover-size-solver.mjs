import { SIZE_SOLVER_THRESHOLDS } from './cover-policy.mjs';

export function selectSizeSolverFromStats(stats, requested = 'auto', {cpsatAvailable = true} = {}) {
  if (!['auto', 'rust', 'cpsat', 'highs'].includes(requested)) {
    throw new RangeError('invalid sizeSolver: ' + requested);
  }
  for (const key of ['cases', 'solutions', 'entries']) {
    if (!Number.isSafeInteger(stats[key]) || stats[key] < 0) {
      throw new RangeError('invalid cover kernel statistic: ' + key);
    }
  }
  if (stats.cases === 0) return 'kernel';
  // Explicit requests are never changed by environment availability.
  if (requested !== 'auto') return requested;
  const t = SIZE_SOLVER_THRESHOLDS.cpsatMinKernel;
  return stats.cases >= t.minCases
    && stats.solutions >= t.minSolutions
    && stats.entries >= t.minEntries ? (cpsatAvailable ? 'cpsat' : 'highs') : 'rust';
}

export function selectSizeSolver(kernel, requested = 'auto', availability = {}) {
  return selectSizeSolverFromStats({
    cases: kernel.cases.length,
    solutions: kernel.solutionIds.length,
    entries: kernel.entryCount ?? kernel.cases.reduce((n, row) => n + row.length, 0),
  }, requested, availability);
}

export function coverKernelStats(kernel) {
  return {
    cases: kernel?.cases?.length ?? 0,
    solutions: kernel?.solutionIds?.length ?? 0,
    entries: kernel?.entryCount ?? kernel?.cases?.reduce((sum, row) => sum + row.length, 0) ?? 0,
    forced: kernel?.forced?.length ?? 0,
  };
}

export function isHardCoverKernel(kernel) {
  const stats = coverKernelStats(kernel);
  return SIZE_SOLVER_THRESHOLDS.hardKernelRules.some(rule =>
    stats.cases >= rule.minCases && stats.solutions >= rule.minSolutions && stats.entries >= rule.minEntries);
}

export function solveKernelSizeWithRust(prepared, kernel, solver = null) {
  if (!kernel.cases.length) {
    return { count: kernel.forced.length, selected: kernel.forced, kernel, searchedStates: 0, backend: "kernel" };
  }

  // The cover kernel is already a compact numeric-ID matrix. Pass it directly
  // to WASM instead of rebuilding string-key Maps/Sets and then converting them
  // back to numeric CSR in the backend.
  const numeric = solver?.solveCoverSizeIds?.(kernel.cases, kernel.solutionIds.length);
  if (numeric) {
    if (!Number.isFinite(numeric.count)) throw new Error("Rust cover-size kernel solve failed");
    const selected = [...kernel.forced];
    for (const localId of numeric.selectedIds) {
      const originalId = kernel.solutionIds[localId];
      if (originalId === undefined) throw new Error(`Rust kernel result contains an unknown candidate ID: ${localId}`);
      selected.push(originalId);
    }
    selected.sort((a, b) => a - b);
    return {
      count: selected.length,
      selected,
      kernel,
      searchedStates: numeric.searchedStates ?? 0,
      backend: "rust",
    };
  }

  // Custom solvers may expose the string-key cover size API.
  const kernelKeys = kernel.solutionIds.map((id) => prepared.keys[id]);
  const coverage = new Map();
  for (let ci = 0; ci < kernel.cases.length; ci += 1) {
    coverage.set(ci, new Set(kernel.cases[ci].map((id) => kernelKeys[id])));
  }
  const solved = solver?.solveCoverSize?.(coverage);
  if (!Number.isFinite(solved?.count)) throw new Error("Rust cover-size kernel solve failed");
  const remap = new Map(kernelKeys.map((key, id) => [key, kernel.solutionIds[id]]));
  const selected = [...kernel.forced];
  for (const key of solved.keys) {
    const id = remap.get(key);
    if (id === undefined) throw new Error(`Rust kernel result contains an unknown candidate: ${key}`);
    selected.push(id);
  }
  selected.sort((a, b) => a - b);
  return {
    count: selected.length,
    selected,
    kernel,
    searchedStates: solved.searchedStates ?? 0,
    backend: "rust",
  };
}
