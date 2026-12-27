import { keyedRetryableLoader } from "./promise-utils.mjs";
import { createWasmSolver, resetPcWasmInstance } from "./pc-wasm-backend.mjs";

// Latest construction attempt per height, recorded when its factory starts.
const attempts = new Map();
export const solverByHeight = keyedRetryableLoader(height => {
  const attempt = createRuntimeSolver(height);
  attempts.set(height, attempt);
  return attempt;
});

// Every height, in both the PC and Batch runtimes, shares the trapped instance.
// Never call solver_free on it.
export function resetPcSolvers() {
  attempts.clear();
  solverByHeight.clear();
  resetPcWasmInstance();
}

async function createRuntimeSolver(height) {
  if (height <= 4) return createWasmSolver(height);
  return createWasmSolver(height, { legalDonor: await legalDonorFor(height) });
}

// Prefer the 4-line solver, then the other tall solver, so the legal pack is
// decoded once. Donors are picked synchronously from attempts that started
// earlier, so two tall solvers never wait on each other.
async function legalDonorFor(height) {
  const pending = [attempts.get(4), attempts.get(height === 5 ? 6 : 5)].filter(Boolean);
  for (const attempt of pending) {
    const donor = await attempt.catch(() => null);
    if (donor?.ptr) return donor;
  }
  return null;
}
