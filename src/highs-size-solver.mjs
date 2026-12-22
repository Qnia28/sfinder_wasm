import Highs from "./vendor/highs.mjs";
import { bytesFor } from "./pc-wasm-abi.mjs";
import { retryableLoader } from "./promise-utils.mjs";
export const loadHighs = retryableLoader(async () => {
  const wasmBinary = await bytesFor(new URL("../wasm/highs.wasm", import.meta.url));
  return Highs({ wasmBinary, print: () => {}, printErr: () => {} });
});

function variableLines(names, maxLength = 100) {
  const lines = [];
  let current = "";
  for (const name of names) {
    const next = current ? `${current} ${name}` : ` ${name}`;
    if (next.length > maxLength && current) {
      lines.push(current);
      current = ` ${name}`;
    } else current = next;
  }
  if (current) lines.push(current);
  return lines.join("\n");
}

export function buildSizeCoverLp(rawCases, solutionCount) {
  const names = Array.from({ length: solutionCount }, (_, i) => `x${i}`);
  const parts = ["Minimize", ` obj: ${names.join(" + ")}`, "Subject To"];
  for (let ci = 0; ci < rawCases.length; ci += 1) {
    const ids = rawCases[ci];
    if (!ids.length) throw new Error(`uncoverable case ${ci}`);
    parts.push(` c${ci}: ${ids.map((id) => `x${id}`).join(" + ")} >= 1`);
  }
  parts.push("Binary", variableLines(names), "End", "");
  return parts.join("\n");
}

export async function solveSizeWithHighs(rawCases, solutionCount, { signal = null, ...solverOptions } = {}) {
  signal?.throwIfAborted();
  if (rawCases.length === 0) return { count: 0, selected: [], result: null };
  const highs = await loadHighs();
  signal?.throwIfAborted();
  const lp = buildSizeCoverLp(rawCases, solutionCount);
  const result = highs.solve(lp, {
    output_flag: false,
    random_seed: 0,
    mip_rel_gap: 0,
    ...solverOptions,
  });
  if (result.Status !== "Optimal") throw new Error(`HiGHS cover-size status: ${result.Status}`);
  const selected = [];
  for (let i = 0; i < solutionCount; i += 1) {
    if (Number(result.Columns[`x${i}`]?.Primal ?? 0) > 0.5) selected.push(i);
  }
  const chosen = new Set(selected);
  if (selected.length !== Math.round(result.ObjectiveValue)
      || !rawCases.every((row) => row.some((id) => chosen.has(id)))) {
    throw new Error("HiGHS cover-size witness does not cover the original matrix");
  }
  return { count: Math.round(result.ObjectiveValue), selected, result };
}

export async function solveKernelSizeWithHighs(kernel, options = {}) {
  options.signal?.throwIfAborted();
  if (!kernel.cases.length) {
    return { count: kernel.forced.length, selected: kernel.forced, kernel, result: null, backend: "kernel" };
  }
  const solved = await solveSizeWithHighs(kernel.cases, kernel.solutionIds.length, options);
  const selected = [...kernel.forced, ...solved.selected.map((id) => kernel.solutionIds[id])]
    .sort((a, b) => a - b);
  return { count: selected.length, selected, kernel, result: solved.result, backend: "highs" };
}
