import { boardFromFumenPage } from "./board.mjs";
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
import { decodeAndValidate, decodeSourceFumen, validateBooleanOption, withPcPattern } from "./pc-input.mjs";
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
  const calculation = await calculateMinimals({
    sizeSolver: input.sizeSolver,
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
  }, context, expandWorkerPatternCases);
  input.emitProgress?.('encode');
  return {
    normalizedPattern: normalizeFinderPattern(pattern),
    pattern,
    total: calculation.queues.length,
    success: calculation.success,
    minimalCount: calculation.minimalCount,
    coverageCounts: calculation.coverageCounts,
    fumen: encodeMinimalsFumen(calculation),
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

export function encodeMinimalsFumen(calculation) {
  const comments = calculation.coverageCounts.map((count) =>
    `${(count / calculation.queues.length * 100).toFixed(2)}% (${count}/${calculation.queues.length})`);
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
}, context, expandCases = expandPatternCases) {
  validateBooleanOption("useHold", useHold);
  const board = context?.board ?? boardFromFumenPage(decodeSourceFumen(sourceFumen)[0], height);
  const cases = withPcPattern(pattern, { board, clear: height, useHold }, () => expandCases(pattern));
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

function finishMinimals(collected, minimal, coverOptions) {
  if (!Number.isFinite(minimal.count) || !minimal.keys.length) {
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
    minimalCount: minimal.count,
    keys,
    solutions: keys.map((key) => byKey.get(key)),
    coverageCounts: ordered.coverageCounts,
    qualityVector: minimal.qualityVector ?? [],
    qualityProven: minimal.qualityProven ?? true,
    diagnostics: buildCoverDiagnostics(minimal, coverOptions),
  };
}
