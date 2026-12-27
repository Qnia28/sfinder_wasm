import { encodePages } from "./fumen.mjs";
import {
  checkCompactQuality,
  compactGeometry,
  createNumericCoverageFromCsr,
  makeOrderCountQuality,
  orderMinimalKeysByCoverage,
  recordOrderCount,
  transposeCompactCsr,
} from "./cover-matrix.mjs";
import { solveStagedCoverAsync } from "./cover-pipeline.mjs";
import { buildCoverDiagnostics, extractCoverOptions } from "./cover-policy.mjs";
import { expandPatternCases, expandWorkerPatternCases, normalizeFinderPattern } from "./pattern.mjs";
import { expandWeightedPrefixes } from "./pattern-prefix-source.mjs";
import { decodeAndValidate, validateBooleanOption, withPcPattern } from "./pc-input.mjs";
import { enumerateQueuesCached, canUsePatternEnumeration } from "./pc-enumeration-engine.mjs";
import {
  compileMinimalsFastSaveFilter,
  compileMinimalsSaveFilter,
  prepareSaveCase,
  prepareSolutionPieceCounts,
  savedMultiplicityCodePrepared,
} from "./saves.mjs";
import { PACKED_COUNT_OVERFLOW, prepareCompactSaveArrays, savedCodeSwar } from "./save-swar.mjs";
import { compareStableKeys } from "./pc-wasm-abi.mjs";

export async function calculateMinimalsFeature(input) {
  const {
    sourceFumen,
    pattern,
    wantedSave,
    clear = 4,
    solver,
    useHold = true,
  } = input;
  const context = decodeAndValidate(sourceFumen, clear);
  let weight = 1;
  const expandCases = (_pattern, piecesNeeded, depth) => {
    const take = piecesNeeded + (useHold ? 1 : 0);
    // A save filter also reads the pieces after the PC.
    if (depth <= take || compileMinimalsSaveFilter(wantedSave)) return expandWorkerPatternCases(pattern);
    const expanded = expandWeightedPrefixes(pattern, take);
    weight = expanded.weight;
    return expanded.queues.map((queue, index) => ({ caseId: `prefix:${index}`, queue }));
  };
  const calculation = await calculateMinimals({
    sizeSolver: input.sizeSolver,
    sizeTimeLimitMs: input.sizeTimeLimitMs,
    quality: input.quality,
    qualitySolver: input.qualitySolver,
    qualityTuning: input.qualityTuning,
    telemetry: input.telemetry,
    signal: input.signal,
    emitProgress: input.emitProgress,
    sourceFumen,
    pattern,
    wantedSave,
    solver,
    useHold,
    height: clear,
  }, context, expandCases);
  const total = calculation.queues.length * weight;
  const coverageCounts = calculation.coverageCounts.map(count => count * weight);
  input.emitProgress?.('encode');
  return {
    normalizedPattern: normalizeFinderPattern(pattern),
    pattern,
    total,
    success: calculation.success * weight,
    ...countFields(input, calculation.minimalCount, calculation),
    coverageCounts,
    fumen: encodeMinimalsFumen(calculation, coverageCounts, total),
    qualityProven: calculation.qualityProven,
    diagnostics: calculation.diagnostics,
  };
}

export async function calculateMinimals(input, context, expandCases) {
  const coverOptions = extractCoverOptions(input);
  const collected = collectMinimals(input, context, expandCases);
  const minimal = await solveStagedCoverAsync(collected.coverage, {
    emitProgress: input.emitProgress,
    qualityFor: makeOrderCountQuality(collected.qualityIndex),
    solver: input.solver,
    ...coverOptions,
  });
  return finishMinimals(collected, minimal, coverOptions);
}

export function encodeMinimalsFumen(calculation, coverageCounts = calculation.coverageCounts, total = calculation.queues.length) {
  const comments = coverageCounts.map((count) =>
    `${(count / total * 100).toFixed(2)}% (${count}/${total})`);
  return encodePages(
    calculation.board,
    calculation.solutions,
    comments,
    calculation.height ?? 4,
  );
}

function collectMinimals({
  sourceFumen,
  pattern,
  wantedSave,
  solver,
  useHold = true,
  height = 4,
}, context, expandCases = pattern => expandPatternCases(pattern)) {
  validateBooleanOption("useHold", useHold);
  const { board } = context ?? decodeAndValidate(sourceFumen, height);
  const cases = withPcPattern(pattern, { board, clear: height, useHold }, (piecesNeeded, depth) =>
    expandCases(pattern, piecesNeeded, depth));
  const queues = cases.map((entry) => entry.queue);
  if (canUsePatternEnumeration({ cases, solver })) {
    const compact = solver.enumeratePcPatternCompact(board, queues, useHold);
    if (compact) return {
      board, height, cases, queues, wantedSave, hadPcSolution: compact.caseIds.length > 0,
      ...collectCompactMinimals(compact, cases, wantedSave),
    };
  }
  const coverage = new Map();
  const qualityIndex = new Map();
  const matchesSave = prepareSolutionSaveMatcher(wantedSave, cases);
  const byKey = new Map();
  const rows = enumerateQueuesCached({ board, queues, solver, useHold });

  for (let caseIndex = 0; caseIndex < cases.length; caseIndex += 1) {
    const { caseId } = cases[caseIndex];
    for (const solution of rows[caseIndex]) {
      byKey.set(solution.key, solution);
      if (matchesSave && !matchesSave(caseIndex, solution)) continue;
      let keys = coverage.get(caseId);
      if (!keys) {
        keys = new Set();
        coverage.set(caseId, keys);
      }
      keys.add(solution.key);
      recordOrderCount(qualityIndex, caseId, solution);
    }
  }

  return { board, height, cases, queues, coverage, qualityIndex, byKey, wantedSave, hadPcSolution: byKey.size > 0 };
}

function prepareSolutionSaveMatcher(wantedSave, cases) {
  const matches = compileMinimalsSaveFilter(wantedSave);
  if (!matches) return null;
  const saveCases = cases.map((entry) => prepareSaveCase(entry.queue, entry.lastBag));
  const usageByKey = new Map();
  return (caseIndex, solution) => {
    let usage = usageByKey.get(solution.key);
    if (!usage) {
      usage = prepareSolutionPieceCounts(solution);
      usageByKey.set(solution.key, usage);
    }
    return matches(savedMultiplicityCodePrepared(saveCases[caseIndex], usage));
  };
}

export function collectCompactMinimals(compact, cases, wantedSave) {
  const { count, offsets, caseIds, qualities } = compact;
  const geometry = compactGeometry(compact);
  const allKeys = geometry.keys;
  const matches = compileMinimalsFastSaveFilter(wantedSave);
  const swarSave = matches ? prepareCompactSaveArrays(cases) : null;
  let saveCases = matches && !swarSave ? cases.map(entry => prepareSaveCase(entry.queue, entry.lastBag)) : null;
  const caseTotal = cases.length;

  const orderedCases = new Uint32Array(caseTotal);
  const caseLengths = new Uint32Array(caseTotal);
  const solCounts = new Uint32Array(count);
  const keepBits = matches ? new Uint8Array(Math.ceil(caseIds.length / 8)) : null;

  let activeRowCount = 0;
  let maxQuality = 0;
  const u32Qualities = qualities instanceof Uint32Array;
  const u32Len = u32Qualities ? qualities.length : 0;

  for (let si = 0; si < count; si += 1) {
    const start = offsets[si];
    const end = offsets[si + 1];
    if (start === end) continue;
    const uPacked = matches && swarSave ? geometry.usagePacked(si) : 0;
    const usageHigh = (uPacked & 0x08888888) !== 0;
    let usage = matches && (!swarSave || usageHigh) ? geometry.usage(si) : null;
    for (let ei = start; ei < end; ei += 1) {
      const ci = caseIds[ei];
      if (!cases[ci]) throw new Error(`invalid compact case ${ci}`);
      if (matches) {
        let code = -1;
        if (swarSave && !usageHigh) {
          const qPacked = swarSave.packedQueueCounts[ci];
          if ((qPacked & PACKED_COUNT_OVERFLOW) === 0) {
            code = savedCodeSwar(qPacked, swarSave.baseSavedMasks[ci], uPacked);
          }
        }
        if (code < 0) {
          if (!saveCases) saveCases = cases.map(entry => prepareSaveCase(entry.queue, entry.lastBag));
          if (!usage) usage = geometry.usage(si);
          code = savedMultiplicityCodePrepared(saveCases[ci], usage);
        }
        if (!matches(code)) continue;
        keepBits[ei >>> 3] |= 1 << (ei & 7);
      }
      const q = checkCompactQuality(qualities, ei, u32Qualities, u32Len, allKeys[si], cases[ci].caseId);
      if (caseLengths[ci] === 0) orderedCases[activeRowCount++] = ci;
      caseLengths[ci] += 1;
      solCounts[si] += 1;
      if (q > maxQuality) maxQuality = q;
    }
  }

  const activeIds = [];
  for (let si = 0; si < count; si += 1) if (solCounts[si]) activeIds.push(si);
  activeIds.sort((a, b) => compareStableKeys(allKeys[a], allKeys[b]));

  const [csr] = transposeCompactCsr(compact, allKeys, cases, activeIds, [{
    solCounts, rowCases: orderedCases.subarray(0, activeRowCount), caseLengths,
  }], { keepBits });
  const { coverage, qualityIndex, coverageCount } = createNumericCoverageFromCsr({ ...csr, maxQuality });
  return { coverage, qualityIndex, coverageCount, byKey: geometry.byKey };
}

function countFields(options, minimalCount, { keys, sizeLowerBound }) {
  if (options.sizeTimeLimitMs === undefined) return { minimalCount };
  return { minimalCount, coverCount: keys.length, sizeProven: minimalCount !== null,
    sizeLowerBound: sizeLowerBound ?? minimalCount };
}

function finishMinimals(collected, minimal, coverOptions) {
  if (!minimal.keys.length) {
    const reason = collected.hadPcSolution && collected.wantedSave
      ? `no PC solutions matched wantedSave (${collected.wantedSave})`
      : "no PC solutions found for the given board and pattern";
    throw new Error(`no minimal: ${reason}`);
  }
  const { board, height, cases, queues, coverage, byKey } = collected;
  const ordered = orderMinimalKeysByCoverage(minimal.keys, coverage, collected.coverageCount);
  const keys = ordered.keys;
  return {
    board,
    height,
    cases,
    queues,
    get coverage() { return coverage.toMap ? coverage.toMap() : coverage; },
    success: coverage.size,
    ...countFields(coverOptions, minimal.count, minimal),
    keys,
    // Cases sharing a drawing can save different pieces; 7 means unassigned.
    solutions: keys.map((key) => ({ ...byKey.get(key), saved: 7 })),
    coverageCounts: ordered.coverageCounts,
    qualityVector: minimal.qualityVector ?? [],
    qualityProven: minimal.qualityProven ?? true,
    diagnostics: buildCoverDiagnostics(minimal, coverOptions),
  };
}
