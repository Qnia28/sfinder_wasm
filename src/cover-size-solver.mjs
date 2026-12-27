import { hardKernelRules } from './cover-policy.mjs';

export function coverKernelStats(kernel) {
  return {
    cases: kernel?.cases?.length ?? 0,
    solutions: kernel?.solutionIds?.length ?? 0,
    entries: kernel?.entryCount ?? kernel?.cases?.reduce((sum, row) => sum + row.length, 0) ?? 0,
    forced: kernel?.forced?.length ?? 0,
  };
}

export function isHardCoverKernel(stats) {
  return hardKernelRules.some(rule =>
    stats.cases >= rule.minCases && stats.solutions >= rule.minSolutions && stats.entries >= rule.minEntries);
}

export function solveKernelSizeWithRust(kernel, solver, { stateBudget = null, bestEffort = false } = {}) {
  if (!kernel.cases.length) {
    return { count: kernel.forced.length, selected: kernel.forced, kernel, searchedStates: 0, backend: "kernel", completed: true };
  }

  // The cover kernel is already a compact numeric-ID matrix. Pass it directly
  // to WASM instead of rebuilding string-key Maps/Sets and then converting them
  // back to numeric CSR in the backend.
  const numeric = bestEffort
    ? solver.solveCoverSizeBestEffortIds(kernel.cases, kernel.solutionIds.length, stateBudget)
    : stateBudget == null
      ? solver?.solveCoverSizeIds?.(kernel.cases, kernel.solutionIds.length)
      : solver?.solveCoverSizeIds?.(kernel.cases, kernel.solutionIds.length, { stateBudget });
  if (numeric?.budgetExceeded || numeric?.completed === false) {
    if (stateBudget == null || numeric.budgetExceeded === false) throw new Error("Rust cover-size kernel solve failed");
    return { completed: false, budgetExceeded: true, kernel, searchedStates: numeric.searchedStates ?? 0, backend: "rust" };
  }
  if (!Number.isFinite(numeric?.count)) throw new Error("Rust cover-size kernel solve failed");
  const selected = [...kernel.forced];
  for (const localId of numeric.selectedIds) {
    const originalId = kernel.solutionIds[localId];
    if (originalId === undefined) throw new Error(`Rust kernel result contains an unknown candidate ID: ${localId}`);
    selected.push(originalId);
  }
  selected.sort((a, b) => a - b);
  const unproven = bestEffort && numeric.lowerBound !== numeric.count;
  return {
    count: selected.length,
    selected,
    kernel,
    searchedStates: numeric.searchedStates ?? 0,
    backend: "rust",
    completed: !unproven,
    ...(unproven ? { budgetExceeded: true, lowerBound: kernel.forced.length + numeric.lowerBound } : {}),
  };
}
