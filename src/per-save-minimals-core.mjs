import { WasmPcSolver } from './pc-wasm-backend.mjs';
import { solveCoverIdsPacked } from './pc-wasm-cover.mjs';
import {
  allowsSmallCoverShortcut, resolvePipelineOptions, isOptimalQuality,
  buildCoverDiagnostics, computeMatrixFeatures, createBoundedTelemetry, shortcutOptimalTelemetry,
} from './cover-policy.mjs';
import { QualityBatch } from './quality-scheduler.mjs';
import {
  buildCoverResult,
  canonicalKeyOrder,
  checkCompactQuality,
  compactGeometry,
  createNumericCoverageFromCsr,
  makeOrderCountQuality,
  numericPacked,
  orderMinimalKeysByCoverage,
  recordOrderCount,
  transposeCompactCsr,
} from "./cover-matrix.mjs";
import { solveMinimumCoverAsync } from "./cover-pipeline.mjs";
import { canUsePatternEnumeration, visitCaseSolutions } from "./pc-enumeration-engine.mjs";
import { PIECE_CODE, TETRIS_DISPLAY_ORDER, pieceFromRustCode, requirePositiveQuality } from "./pc-wasm-abi.mjs";
import {
  PER_SAVE_DISPLAY_ORDER, unusedPieceForSolution, prepareQueuePieceCounts,
  prepareSolutionPieceCounts, unusedPiecePrepared,
} from "./saves.mjs";
import {
  PACKED_COUNT_OVERFLOW,
  packQueueCounts,
  singleUnusedPieceIndexSwar,
} from "./save-swar.mjs";

export { PER_SAVE_DISPLAY_ORDER, unusedPieceForSolution } from "./saves.mjs";

function normalizeCases(queues) {
  return queues.map((entry, index) =>
    typeof entry === "string" ? { caseId: `queue:${index}`, queue: entry } : entry);
}

export function perSaveLabel(piece, { pcSuccess, success, saveRate, guaranteed }) {
  if (guaranteed) return `☆ Save ${piece}`;
  if (pcSuccess === 0 || saveRate === null) return `Save ${piece} (N/A)`;
  return `Save ${piece} (${(saveRate * 100).toFixed(2)}%)`;
}

function directSingleQueueResult({ board, cases, direct, displayOrder, coverOptions }) {
  const entry = cases[0];
  const bestByPiece = new Map();
  for (const solution of direct) {
    const piece = pieceFromRustCode(solution.saved);
    if (piece) bestByPiece.set(piece, solution);
  }
  const pcSuccess = direct.length ? 1 : 0;
  const results = {};
  for (const piece of displayOrder) {
    const solution = bestByPiece.get(piece);
    const success = solution ? 1 : 0;
    const saveRate = pcSuccess === 0 ? null : success / pcSuccess;
    const guaranteed = pcSuccess > 0 && success === pcSuccess;
    const coverage = new Map();
    if (solution) coverage.set(entry.caseId, new Set([solution.key]));
    const playableOrderCount = solution ? requirePositiveQuality(solution.orderCount, {
      key: solution.key,
      caseId: entry.caseId,
      label: "playableOrderCount",
    }) : null;
    const data = {
      piece,
      success,
      pcSuccess,
      total: 1,
      saveRate,
      guaranteed,
      minimalCount: success,
      keys: solution ? [solution.key] : [],
      solutions: solution ? [solution] : [],
      coverageCounts: solution ? [1] : [],
      coverage,
      qualityVector: solution ? [playableOrderCount] : [],
      playableOrderCount,
      qualityProven: true,
      diagnostics: buildCoverDiagnostics({
        qualityOutcome: success ? "direct" : "empty",
        resolvedQualitySolver: "direct",
        sizeResolved: "direct",
        ...shortcutOptimalTelemetry(coverOptions, success ? 'small' : 'empty'),
      }, coverOptions),
    };
    data.label = perSaveLabel(piece, data);
    results[piece] = data;
  }
  return { board, queues: [entry.queue], total: 1, pcSuccess, pcRate: pcSuccess, results };
}

function collectPerSaveData({ board, cases, solver, useHold, displayOrder }) {
  const coverageByPiece = new Map([...displayOrder].map((piece) => [piece, new Map()]));
  const qualityIndex = new Map();
  const queueCounts = cases.map((entry) => prepareQueuePieceCounts(entry.queue));
  const usageByKey = new Map();
  const { caseHasSolution, byKey } = visitCaseSolutions({
    board,
    cases,
    solver,
    useHold,
    visit: (entry, caseIndex, solution, orderCount) => {
      recordOrderCount(qualityIndex, entry.caseId, { key: solution.key, orderCount });
      let usage = usageByKey.get(solution.key);
      if (!usage) {
        usage = prepareSolutionPieceCounts(solution);
        usageByKey.set(solution.key, usage);
      }
      const saved = unusedPiecePrepared(queueCounts[caseIndex], usage);
      let keys = coverageByPiece.get(saved).get(entry.caseId);
      if (!keys) {
        keys = new Set();
        coverageByPiece.get(saved).set(entry.caseId, keys);
      }
      keys.add(solution.key);
    },
  });
  return {
    coverageByPiece,
    qualityFor: makeOrderCountQuality(qualityIndex),
    byKey,
    pcSuccess: caseHasSolution.reduce((count, value) => count + value, 0),
  };
}

function finishPieceResult(args) {
  const job = args.minimal?.qualityPending;
  if (job) {
    const pending = job.then(minimal => finishPieceResultNow({ ...args, minimal }));
    pending.catch(() => {});
    return pending;
  }
  return finishPieceResultNow(args);
}

function finishPieceResultNow({
  piece, coverage, successOverride = null, coverageCountForKey = null,
  pcSuccess, total, minimal, byKey, coverOptions,
}) {
  const success = successOverride ?? coverage.size;
  const saveRate = pcSuccess === 0 ? null : success / pcSuccess;
  const guaranteed = pcSuccess > 0 && success === pcSuccess;
  let minimalCount = 0;
  let keys = [];
  let solutions = [];
  let coverageCounts = [];
  let qualityVector = [];
  if (minimal && Number.isFinite(minimal.count) && minimal.keys.length) {
    minimalCount = minimal.count;
    const ordered = orderMinimalKeysByCoverage(minimal.keys, coverage, coverageCountForKey);
    keys = ordered.keys;
    coverageCounts = ordered.coverageCounts;
    solutions = keys.map((key) => ({ ...byKey.get(key), saved: PIECE_CODE[piece] }));
    qualityVector = minimal.qualityVector ?? [];
  }
  const data = {
    piece,
    success,
    pcSuccess,
    total,
    saveRate,
    guaranteed,
    minimalCount,
    keys,
    solutions,
    coverageCounts,
    coverage: coverage ?? new Map(),
    qualityVector,
    playableOrderCount: total === 1 && solutions.length
      ? requirePositiveQuality(qualityVector[0], {
        key: keys[0] ?? null,
        label: "playableOrderCount",
      })
      : null,
    qualityProven: minimal?.qualityProven ?? true,
    diagnostics: buildCoverDiagnostics(minimal, coverOptions),
  };
  data.label = perSaveLabel(piece, data);
  return data;
}

function maybeDirect({ board, cases, solver, useHold, displayOrder, coverOptions }) {
  if (cases.length !== 1) return null;
  const direct = solver.perSaveBest(board, cases[0].queue, useHold);
  return directSingleQueueResult({ board, cases, direct, displayOrder, coverOptions });
}

async function compactPerSaveResults({ board, cases, useHold, displayOrder, includeCoverage, coverOptions, directAllowed }) {
  const { solver } = coverOptions;
  const compact = solver.enumeratePcPatternCompact(board, cases.map(entry => entry.queue), useHold);
  if (!compact) return null;
  const geometry = compactGeometry(compact);
  const caseTotal = cases.length;
  const solTotal = compact.count;
  const groupCount = displayOrder.length;

  const pieceToGroup = new Int8Array(7).fill(-1);
  for (let g = 0; g < groupCount; g += 1) {
    const oi = TETRIS_DISPLAY_ORDER.indexOf(displayOrder[g]);
    if (oi >= 0) pieceToGroup[oi] = g;
  }

  const packedQueueCounts = new Uint32Array(caseTotal);
  let fallbackQueueCounts = null;
  for (let ci = 0; ci < caseTotal; ci += 1) {
    const packed = packQueueCounts(cases[ci].queue);
    if (packed < 0) {
      if (!fallbackQueueCounts) fallbackQueueCounts = cases.map(entry => prepareQueuePieceCounts(entry.queue));
      packedQueueCounts[ci] = PACKED_COUNT_OVERFLOW;
    } else {
      packedQueueCounts[ci] = packed;
    }
  }

  const edgeGroup = new Uint8Array(compact.caseIds.length);
  const groupRowLen = Array.from({ length: groupCount }, () => new Uint32Array(caseTotal));
  const groupSolCount = Array.from({ length: groupCount }, () => new Uint32Array(solTotal));
  const groupEdgeTotal = new Uint32Array(groupCount);
  const groupMaxQuality = new Uint32Array(groupCount);
  const caseHasSolution = new Uint8Array(caseTotal);
  const allKeys = geometry.keys;

  const u32Qualities = compact.qualities instanceof Uint32Array;
  const u32Len = u32Qualities ? compact.qualities.length : 0;

  for (let si = 0; si < solTotal; si += 1) {
    const start = compact.offsets[si];
    const end = compact.offsets[si + 1];
    if (start === end) continue;
    const packedUsage = geometry.usagePacked(si);
    const usageHigh = (packedUsage & 0x08888888) !== 0;
    let fallbackUsage = null;
    for (let ei = start; ei < end; ei += 1) {
      const ci = compact.caseIds[ei];
      if (!cases[ci]) throw new Error(`invalid compact case ${ci}`);
      const qPacked = packedQueueCounts[ci];
      const oi = !usageHigh && (qPacked & PACKED_COUNT_OVERFLOW) === 0
        ? singleUnusedPieceIndexSwar(qPacked, packedUsage)
        : -1;
      let g;
      if (oi >= 0) {
        g = pieceToGroup[oi];
        if (g < 0) throw new Error(`invalid saved piece ${TETRIS_DISPLAY_ORDER[oi]}`);
      } else {
        if (!fallbackQueueCounts) fallbackQueueCounts = cases.map(entry => prepareQueuePieceCounts(entry.queue));
        if (!fallbackUsage) fallbackUsage = geometry.usage(si);
        const piece = unusedPiecePrepared(fallbackQueueCounts[ci], fallbackUsage);
        const poi = TETRIS_DISPLAY_ORDER.indexOf(piece);
        g = poi >= 0 ? pieceToGroup[poi] : -1;
        if (g < 0) throw new Error(`invalid saved piece ${String(piece)}`);
      }
      const q = checkCompactQuality(compact.qualities, ei, u32Qualities, u32Len, allKeys[si], cases[ci].caseId);
      edgeGroup[ei] = g;
      groupRowLen[g][ci] += 1;
      groupSolCount[g][si] += 1;
      groupEdgeTotal[g] += 1;
      if (q > groupMaxQuality[g]) groupMaxQuality[g] = q;
      caseHasSolution[ci] = 1;
    }
  }

  let pcSuccess = 0;
  for (let ci = 0; ci < caseTotal; ci += 1) pcSuccess += caseHasSolution[ci];

  // Sort canonical stable keys once; every piece takes a sorted subsequence of this order.
  const order = canonicalKeyOrder(allKeys);
  const groups = groupRowLen.map((caseLengths, g) => {
    if (groupEdgeTotal[g] === 0) return null;
    const rowCases = [];
    for (let ci = 0; ci < caseTotal; ci += 1) if (caseLengths[ci] > 0) rowCases.push(ci);
    return { solCounts: groupSolCount[g], rowCases, caseLengths };
  });
  const groupCsr = transposeCompactCsr(compact, allKeys, cases, order, groups, { edgeGroup });

  const results = {};

  const { smallExactMaxCandidates = 48 } = coverOptions;
  const smallLimit = directAllowed ? Math.max(0, Math.floor(Number(smallExactMaxCandidates) || 0)) : 0;
  const usePacked = solver instanceof WasmPcSolver && solver.solveCoverIds === WasmPcSolver.prototype.solveCoverIds;
  for (let g = 0; g < groupCount; g += 1) {
    const piece = displayOrder[g];
    const csr = groupCsr[g];
    let view = null;
    let minimal = null;
    const rowCount = csr ? csr.orderedCaseIds.length : 0;

    if (csr) {
      view = createNumericCoverageFromCsr({ ...csr, maxQuality: groupMaxQuality[g] });
      if (smallLimit > 0 && csr.keys.length <= smallLimit) {
        coverOptions.emitProgress?.('cover-size');
        const trace = isOptimalQuality(coverOptions.quality) ? null : createBoundedTelemetry(coverOptions.telemetry, coverOptions.quality);
        const start = coverOptions.telemetry && performance.now();
        const exact = usePacked
          ? solveCoverIdsPacked(solver, numericPacked(view.prepared), csr.keys.length)
          : solver.solveCoverIds(view.prepared.cases, csr.keys.length);
        if (exact && Number.isFinite(exact.count)) {
          const result = { count: exact.count, keys: exact.selectedIds.map(id => csr.keys[id]),
            qualityVector: exact.qualityVector, searchedStates: exact.searchedStates ?? 0 };
          trace?.end('small', start, result);
          if (trace?.data.telemetryMode === 'trace') trace.data.matrix = computeMatrixFeatures(view.prepared, result.count);
          minimal = buildCoverResult(result, {
            qualityOutcome: 'small-exact', resolvedQualitySolver: 'rust-combined',
            sizeRequested: coverOptions.sizeSolver, sizeResolved: 'rust',
            ...(trace ? { telemetry: trace.finish('small-exact') }
              : shortcutOptimalTelemetry(coverOptions, 'small', start ? performance.now() - start : 0, view.prepared, result.count)),
          });
        }
      }
      if (!minimal) {
        minimal = await solveMinimumCoverAsync(view.coverage, {
          ...coverOptions, qualityFor: makeOrderCountQuality(view.qualityIndex),
          transferThresholdMatrix: !includeCoverage,
        });
      }
    }

    const coverage = includeCoverage ? (view ? view.coverage.toMap() : new Map()) : null;
    results[piece] = finishPieceResult({
      piece,
      coverage,
      successOverride: rowCount,
      coverageCountForKey: view ? view.coverageCount : () => 0,
      pcSuccess,
      total: caseTotal,
      minimal: minimal ?? (coverOptions.telemetry && shortcutOptimalTelemetry(coverOptions, 'empty')),
      byKey: geometry.byKey,
      coverOptions,
    });
  }
  return {
    board,
    queues: cases.map(entry => entry.queue),
    total: caseTotal,
    pcSuccess,
    pcRate: caseTotal ? pcSuccess / caseTotal : null,
    results: await resolvePieceResults(results, coverOptions.qualityBatch),
  };
}

export async function calculatePerSaveMinimalsFromBoardAsync({
  board,
  queues,
  solver,
  useHold = true,
  displayOrder = PER_SAVE_DISPLAY_ORDER,
  includeCoverage = true,
  qualityWorkers = 'auto',
  ...options
}) {
  options.signal?.throwIfAborted();
  if (qualityWorkers !== 'auto' && (!Number.isInteger(qualityWorkers) || qualityWorkers < 0 || qualityWorkers > 4)) {
    throw new RangeError('qualityWorkers must be auto or an integer in 0..4');
  }
  const normalized = resolvePipelineOptions(options);
  if (normalized.sizeTimeLimitMs !== undefined) throw new RangeError('sizeTimeLimitMs is only supported by minimals');
  const coverOptions = { ...options, ...normalized, solver };
  if (qualityWorkers !== 0 && solver instanceof WasmPcSolver && isOptimalQuality(coverOptions.quality)) {
    coverOptions.qualityBatch = new QualityBatch(qualityWorkers, options.signal);
  }
  const cases = normalizeCases(queues);
  const directAllowed = coverOptions.sizeSolver === 'auto' && allowsSmallCoverShortcut(coverOptions.quality, coverOptions.qualitySolver);
  const direct = directAllowed ? maybeDirect({ board, cases, solver, useHold, displayOrder, coverOptions }) : null;
  if (direct) return direct;

  if (typeof solver?.solveCoverIds === "function" && canUsePatternEnumeration({ cases, solver })) {
    const compact = await compactPerSaveResults({ board, cases, useHold, displayOrder, includeCoverage, coverOptions, directAllowed });
    if (compact) return compact;
  }

  const collected = collectPerSaveData({ board, cases, solver, useHold, displayOrder });
  const results = {};
  for (const piece of displayOrder) {
    const coverage = collected.coverageByPiece.get(piece);
    const minimal = coverage.size > 0
      ? await solveMinimumCoverAsync(coverage, { ...coverOptions, qualityFor: collected.qualityFor })
      : coverOptions.telemetry && shortcutOptimalTelemetry(coverOptions, 'empty');
    results[piece] = finishPieceResult({
      piece,
      coverage,
      pcSuccess: collected.pcSuccess,
      total: cases.length,
      minimal,
      byKey: collected.byKey,
      coverOptions,
    });
  }
  return {
    board,
    queues: cases.map((entry) => entry.queue),
    total: cases.length,
    pcSuccess: collected.pcSuccess,
    pcRate: cases.length === 0 ? null : collected.pcSuccess / cases.length,
    results: await resolvePieceResults(results, coverOptions.qualityBatch),
  };
}

async function resolvePieceResults(results, batch) {
  if (!Object.values(results).some(value => value instanceof Promise)) return results;
  await batch?.finish();
  const entries = await Promise.all(Object.entries(results).map(async ([piece, value]) => [piece, await value]));
  return Object.fromEntries(entries);
}
