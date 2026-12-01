import { WasmPcSolver } from './wasm-backend.mjs';
import { minimumCoverIdsPacked } from './pc-wasm-min-cover.mjs';
import { compareStableKeys } from './stable-key.mjs';
import { withSecondaryPool } from "./exact-secondary-pool.mjs";
import { withFilterCoverPool } from "./filter-cover-pool.mjs";
import {primaryRequest} from "./primary-backend.mjs";
import {compactGeometry} from "./compact-geometry.mjs";
import {createNumericCoverage, createNumericCoverageFromCsr, numericPacked} from "./numeric-cover-data.mjs";
import { makeOrderCountQuality, recordOrderCount } from "./human-ranking.mjs";
import { minimumCover } from "./min-cover.mjs";
import { minimumCoverAdaptiveAsync } from "./min-cover-adaptive.mjs";
import { DEFAULT_FAST_POLICY } from './fast-budget-policy.mjs';
import { normalizeSecondary } from './min-cover-three-engine.mjs';
import { orderMinimalKeysByCoverage } from "./minimal-order.mjs";
import { canUsePatternEnumeration, enumerateCases, visitCaseSolutions } from "./pc-enumeration-engine.mjs";
import { TETRIS_DISPLAY_ORDER, pieceFromRustCode } from "./piece-order.mjs";
import { PER_SAVE_DISPLAY_ORDER, unusedPieceForSolution } from "./save-piece.mjs";
import { requirePositiveQuality } from "./quality-contract.mjs";
import {
  prepareQueuePieceCounts,
  prepareSolutionPieceCounts,
  unusedPiecePrepared,
} from "./saves.mjs";

export { PER_SAVE_DISPLAY_ORDER, unusedPieceForSolution } from "./save-piece.mjs";

function normalizeCases(queues) {
  return queues.map((entry, index) =>
    typeof entry === "string" ? { caseId: `legacy:${index}`, queue: entry } : entry);
}

export function perSaveLabel(piece, { pcSuccess, success, saveRate, guaranteed }) {
  if (guaranteed) return `☆ Save ${piece}`;
  if (pcSuccess === 0 || saveRate === null) return `Save ${piece} (N/A)`;
  return `Save ${piece} (${(saveRate * 100).toFixed(2)}%)`;
}

function directSingleQueueResult({ board, cases, direct, displayOrder }) {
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
      humanQualityVector: solution ? [playableOrderCount] : [],
      playableOrderCount,
      minimumCoverBackend: "direct",
      cardinalityBackend: "direct",
      qualityBackend: "direct-exact",
      humanQualityExact: true,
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
  const job = args.minimal?.filterPending ?? args.minimal?.secondaryPending;
  if (job) {
    const pending = job.then(minimal => finishPieceResultNow({ ...args, minimal }));
    pending.catch(() => {});
    return pending;
  }
  return finishPieceResultNow(args);
}

function finishPieceResultNow({
  piece, coverage, successOverride = null, coverageCountForKey = null,
  pcSuccess, total, minimal, byKey,
}) {
  const success = successOverride ?? coverage.size;
  const saveRate = pcSuccess === 0 ? null : success / pcSuccess;
  const guaranteed = pcSuccess > 0 && success === pcSuccess;
  let minimalCount = 0;
  let keys = [];
  let solutions = [];
  let coverageCounts = [];
  let humanQualityVector = [];
  if (minimal && Number.isFinite(minimal.count) && minimal.keys.length) {
    minimalCount = minimal.count;
    if (coverageCountForKey) {
      const ordered = minimal.keys
        .map((key) => ({ key, coverageCount: coverageCountForKey(key) }))
        .sort((left, right) => right.coverageCount - left.coverageCount || left.key.localeCompare(right.key));
      keys = ordered.map((row) => row.key);
      coverageCounts = ordered.map((row) => row.coverageCount);
    } else {
      const ordered = orderMinimalKeysByCoverage(minimal.keys, coverage);
      keys = ordered.keys;
      coverageCounts = ordered.coverageCounts;
    }
    solutions = keys.map((key) => byKey.get(key));
    humanQualityVector = minimal.qualityVector ?? [];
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
    humanQualityVector,
    playableOrderCount: total === 1 && solutions.length
      ? requirePositiveQuality(humanQualityVector[0], {
        key: keys[0] ?? null,
        label: "playableOrderCount",
      })
      : null,
    minimumCoverBackend: minimal?.backend ?? (success > 0 ? "rust-legacy" : null),
    primaryRequested: minimal?.primaryRequested ?? "auto",
    primaryResolved: minimal?.primaryResolved ?? null,
    cardinalityBackend: minimal?.cardinalityBackend ?? null,
    qualityBackend: minimal?.qualityBackend ?? null,
    fastDecision: minimal?.fastDecision ?? null,
    fastProbeBudget: minimal?.fastProbeBudget ?? null,
    fastProbeStates: minimal?.fastProbeStates ?? null,
    fastDominancePreviewBudget: minimal?.fastDominancePreviewBudget ?? null,
    fastThresholdBudget: minimal?.fastThresholdBudget ?? null,
    fastTelemetry: minimal?.fastTelemetry ?? null,
    humanQualityExact: minimal?.qualityExact ?? true,
  };
  data.label = perSaveLabel(piece, data);
  return data;
}

function maybeDirect({ board, cases, solver, useHold, candidateLimit, displayOrder }) {
  if (cases.length !== 1 || typeof solver.perSaveBest !== "function") return null;
  const direct = solver.perSaveBest(board, cases[0].queue, useHold, { candidateLimit });
  return Array.isArray(direct) ? directSingleQueueResult({ board, cases, direct, displayOrder }) : null;
}

function collectPatternPerSaveNumeric({ board, cases, solver, useHold, displayOrder }) {
  const path = enumerateCases({ board, cases, solver, useHold });
  if (path.mode !== "pattern") return null;
  const solutions = [...path.rows].sort((left, right) => compareStableKeys(left.key, right.key));
  const idByKey = new Map(solutions.map((solution, id) => [solution.key, id]));
  const byKey = new Map(solutions.map((solution) => [solution.key, solution]));
  const pieceIndex = new Map([...displayOrder].map((piece, index) => [piece, index]));
  const rowsByPiece = Array.from({ length: displayOrder.length }, () => Array(cases.length));
  const coverageCountsByPiece = Array.from(
    { length: displayOrder.length }, () => new Uint32Array(solutions.length),
  );
  const candidateSeenByPiece = Array.from(
    { length: displayOrder.length }, () => new Uint8Array(solutions.length),
  );
  const candidateCounts = new Uint32Array(displayOrder.length);
  const caseHasSolution = new Uint8Array(cases.length);
  const queueCounts = cases.map((entry) => prepareQueuePieceCounts(entry.queue));
  const usageById = new Array(solutions.length);

  for (const solution of path.rows) {
    const id = idByKey.get(solution.key);
    let usage = usageById[id];
    if (!usage) usageById[id] = usage = prepareSolutionPieceCounts(solution);
    for (const hit of solution.coverage) {
      const caseIndex = hit.caseIndex;
      caseHasSolution[caseIndex] = 1;
      const saved = unusedPiecePrepared(queueCounts[caseIndex], usage);
      const pi = pieceIndex.get(saved);
      if (pi === undefined) throw new Error(`invalid saved piece ${String(saved)}`);
      let row = rowsByPiece[pi][caseIndex];
      if (!row) rowsByPiece[pi][caseIndex] = row = [];
      row.push([id, requirePositiveQuality(hit.orderCount, {
        key: solution.key,
        caseId: cases[caseIndex]?.caseId ?? caseIndex,
        label: "playableOrderCount",
      })]);
      coverageCountsByPiece[pi][id] += 1;
      if (!candidateSeenByPiece[pi][id]) {
        candidateSeenByPiece[pi][id] = 1;
        candidateCounts[pi] += 1;
      }
    }
  }
  return {
    solutions, byKey, rowsByPiece, coverageCountsByPiece, candidateCounts,
    pcSuccess: caseHasSolution.reduce((count, value) => count + value, 0),
  };
}

function numericRowsToCoverage(rows, cases, solutions) {
  const coverage = new Map();
  const qualityIndex = new Map();
  for (let caseIndex = 0; caseIndex < rows.length; caseIndex += 1) {
    const row = rows[caseIndex];
    if (!row?.length) continue;
    const caseId = cases[caseIndex].caseId;
    const keys = new Set();
    const qualityByKey = new Map();
    for (const [id, quality] of row) {
      const key = solutions[id].key;
      keys.add(key);
      qualityByKey.set(key, quality);
    }
    coverage.set(caseId, keys);
    qualityIndex.set(caseId, qualityByKey);
  }
  return { coverage, qualityFor: makeOrderCountQuality(qualityIndex) };
}

const DISPLAY_CHAR_INDEX = new Int8Array(128).fill(-1);
for (let i = 0; i < TETRIS_DISPLAY_ORDER.length; i += 1) {
  DISPLAY_CHAR_INDEX[TETRIS_DISPLAY_ORDER.charCodeAt(i)] = i;
}

async function compactPerSaveResults({ board, cases, solver, useHold, displayOrder,
  requestedPrimary, exactHumanQuality, primary, useHiGHS, fastStateBudget,
  fastPolicy, fastPreviewBudget, fastGraceBudget, fastDiagnostics,
  tinyExactMaxCandidates, includeCoverage, deferExactSecondary, deferFilterCover, secondary, signal }) {
  if (typeof solver.enumeratePcPatternCompact !== 'function') return null;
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

  // Pack queue piece counts into 7 x 4-bit nibbles (fast path when every count <= 7).
  const packedQueueCounts = new Uint32Array(caseTotal);
  let fallbackQueueCounts = null;
  for (let ci = 0; ci < caseTotal; ci += 1) {
    const queue = cases[ci].queue;
    let c0 = 0, c1 = 0, c2 = 0, c3 = 0, c4 = 0, c5 = 0, c6 = 0;
    if (typeof queue === 'string') {
      for (let i = 0; i < queue.length; i += 1) {
        const code = queue.charCodeAt(i);
        const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
        if (oi === 0) c0++; else if (oi === 1) c1++; else if (oi === 2) c2++;
        else if (oi === 3) c3++; else if (oi === 4) c4++; else if (oi === 5) c5++;
        else if (oi === 6) c6++;
      }
    } else {
      for (let i = 0; i < queue.length; i += 1) {
        const piece = queue[i];
        const code = typeof piece === 'string' && piece.length === 1 ? piece.charCodeAt(0) : -1;
        const oi = code >= 0 && code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
        if (oi === 0) c0++; else if (oi === 1) c1++; else if (oi === 2) c2++;
        else if (oi === 3) c3++; else if (oi === 4) c4++; else if (oi === 5) c5++;
        else if (oi === 6) c6++;
      }
    }
    if ((c0 | c1 | c2 | c3 | c4 | c5 | c6) > 7) {
      if (!fallbackQueueCounts) fallbackQueueCounts = cases.map(entry => prepareQueuePieceCounts(entry.queue));
      packedQueueCounts[ci] = 0x80000000;
    } else {
      packedQueueCounts[ci] = c0 | (c1 << 4) | (c2 << 8) | (c3 << 12) | (c4 << 16) | (c5 << 20) | (c6 << 24);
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
      let oi = -1;
      if (!usageHigh && (qPacked & 0x80000000) === 0) {
        const diff = (qPacked | 0x08888888) - packedUsage;
        if ((diff & 0x08888888) === 0x08888888) {
          const rem = diff & 0x07777777;
          if (rem !== 0 && (rem & (rem - 1)) === 0 && (rem & 0x01111111) !== 0) {
            oi = (31 - Math.clz32(rem)) >>> 2;
          }
        }
      }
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
      const q = compact.qualities[ei];
      if (u32Qualities && ei < u32Len) {
        if (q === 0) requirePositiveQuality(q, { key: allKeys[si], caseId: cases[ci].caseId });
      } else {
        requirePositiveQuality(q, { key: allKeys[si], caseId: cases[ci].caseId });
      }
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
  const order = new Array(solTotal);
  for (let i = 0; i < solTotal; i += 1) order[i] = i;
  order.sort((a, b) => compareStableKeys(allKeys[a], allKeys[b]));

  const gKeys = new Array(groupCount);
  const gCoverageCounts = new Array(groupCount);
  const gSolMap = new Array(groupCount);
  const gOrderedCaseIds = new Array(groupCount);
  const gRowOfCase = new Array(groupCount);
  const gOffsets = new Array(groupCount);
  const gWritePos = new Array(groupCount);
  const gIds = new Array(groupCount);
  const gQualities = new Array(groupCount);

  for (let g = 0; g < groupCount; g += 1) {
    const edgeTotal = groupEdgeTotal[g];
    if (edgeTotal === 0) continue;
    const solCounts = groupSolCount[g];
    const solMap = new Int32Array(solTotal).fill(-1);
    const keys = [];
    const counts = [];
    for (let rank = 0; rank < solTotal; rank += 1) {
      const si = order[rank];
      const c = solCounts[si];
      if (c > 0) {
        solMap[si] = keys.length;
        keys.push(allKeys[si]);
        counts.push(c);
      }
    }
    const rowLen = groupRowLen[g];
    let rowCount = 0;
    for (let ci = 0; ci < caseTotal; ci += 1) if (rowLen[ci] > 0) rowCount += 1;
    const orderedCaseIds = new Array(rowCount);
    const rowOfCase = new Int32Array(caseTotal).fill(-1);
    const offsets = new Uint32Array(rowCount + 1);
    const writePos = new Uint32Array(rowCount);
    let r = 0, pos = 0;
    for (let ci = 0; ci < caseTotal; ci += 1) {
      const len = rowLen[ci];
      if (len > 0) {
        rowOfCase[ci] = r;
        orderedCaseIds[r] = cases[ci].caseId;
        offsets[r] = pos;
        writePos[r] = pos;
        pos += len;
        r += 1;
      }
    }
    offsets[rowCount] = pos;
    gKeys[g] = keys;
    gCoverageCounts[g] = Uint32Array.from(counts);
    gSolMap[g] = solMap;
    gOrderedCaseIds[g] = orderedCaseIds;
    gRowOfCase[g] = rowOfCase;
    gOffsets[g] = offsets;
    gWritePos[g] = writePos;
    gIds[g] = new Uint32Array(edgeTotal);
    gQualities[g] = new Uint32Array(edgeTotal);
  }

  for (let si = 0; si < solTotal; si += 1) {
    for (let ei = compact.offsets[si], end = compact.offsets[si + 1]; ei < end; ei += 1) {
      const g = edgeGroup[ei];
      const r = gRowOfCase[g][compact.caseIds[ei]];
      const wp = gWritePos[g][r]++;
      gIds[g][wp] = gSolMap[g][si];
      gQualities[g][wp] = compact.qualities[ei];
    }
  }

  const results = {};
  const tinyLimit = Math.max(0, Math.floor(Number(tinyExactMaxCandidates) || 0));
  const usePackedMinCover = solver instanceof WasmPcSolver
    && solver.minimumCoverIds === WasmPcSolver.prototype.minimumCoverIds;

  for (let g = 0; g < groupCount; g += 1) {
    const piece = displayOrder[g];
    const edgeTotal = groupEdgeTotal[g];
    let view = null;
    let minimal = null;
    const rowCount = edgeTotal > 0 ? gOrderedCaseIds[g].length : 0;

    if (edgeTotal > 0) {
      view = createNumericCoverageFromCsr({
        keys: gKeys[g],
        orderedCaseIds: gOrderedCaseIds[g],
        offsets: gOffsets[g],
        ids: gIds[g],
        qualities: gQualities[g],
        coverageCounts: gCoverageCounts[g],
        maxQuality: groupMaxQuality[g],
      });
      if (exactHumanQuality !== '2x2' && ['auto', 'rust'].includes(secondary) && requestedPrimary === 'auto' && tinyLimit > 0 && gKeys[g].length <= tinyLimit) {
        const exact = usePackedMinCover
          ? minimumCoverIdsPacked(solver, numericPacked(view.prepared), gKeys[g].length)
          : solver.minimumCoverIds(view.prepared.cases, gKeys[g].length);
        if (exact && Number.isFinite(exact.count)) minimal = {
          count: exact.count, keys: exact.selectedIds.map(id => gKeys[g][id]),
          qualityVector: exact.qualityVector, searchedStates: exact.searchedStates ?? 0,
          primaryRequested: requestedPrimary, primaryResolved: 'rust', backend: 'rust-legacy',
          cardinalityBackend: 'rust-legacy-integrated', qualityBackend: 'rust-legacy-exact', qualityExact: true,
        };
      }
      if (!minimal) {
        minimal = await minimumForFilter(view.coverage, {
          qualityFor: makeOrderCountQuality(view.qualityIndex), solver, exactQuality: exactHumanQuality,
          primary, useHiGHS, fastStateBudget, tinyExactMaxCandidates, deferExactSecondary, secondary, signal,
          fastPolicy, fastPreviewBudget, fastGraceBudget, fastDiagnostics,
        }, deferFilterCover);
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
      minimal,
      byKey: geometry.byKey,
    });
  }
  return {
    board,
    queues: cases.map(entry => entry.queue),
    total: caseTotal,
    pcSuccess,
    pcRate: caseTotal ? pcSuccess / caseTotal : null,
    results: await resolvePieceResults(results),
  };
}

// Legacy synchronous exact API retained for compatibility/reference.
export function calculatePerSaveMinimalsFromBoard({
  board,
  queues,
  solver,
  useHold = true,
  displayOrder = PER_SAVE_DISPLAY_ORDER,
  candidateLimit = 16,
}) {
  const cases = normalizeCases(queues);
  const direct = maybeDirect({ board, cases, solver, useHold, candidateLimit, displayOrder });
  if (direct) return direct;
  const collected = collectPerSaveData({ board, cases, solver, useHold, displayOrder });
  const results = {};
  for (const piece of displayOrder) {
    const coverage = collected.coverageByPiece.get(piece);
    const minimal = coverage.size > 0
      ? minimumCover(coverage, { qualityFor: collected.qualityFor, solver })
      : null;
    results[piece] = finishPieceResult({
      piece,
      coverage,
      pcSuccess: collected.pcSuccess,
      total: cases.length,
      minimal,
      byKey: collected.byKey,
    });
  }
  return {
    board,
    queues: cases.map((entry) => entry.queue),
    total: cases.length,
    pcSuccess: collected.pcSuccess,
    pcRate: cases.length === 0 ? null : collected.pcSuccess / cases.length,
    results,
  };
}

// Production adaptive API. Exact human-quality remains the default.
function minimumForFilter(coverage, options, dispatch) {
  return dispatch ? { filterPending: dispatch(coverage, options.qualityFor, options) }
    : minimumCoverAdaptiveAsync(coverage, options);
}

async function calculatePerSaveMinimalsFromBoardInternal({
  board,
  queues,
  solver,
  useHold = true,
  displayOrder = PER_SAVE_DISPLAY_ORDER,
  candidateLimit = 16,
  exactHumanQuality = "true",
  primary = undefined, Primary = undefined,
  useHiGHS = "auto",
  fastStateBudget = undefined,
  fastPolicy = DEFAULT_FAST_POLICY, fastPreviewBudget = undefined, fastGraceBudget = undefined, fastDiagnostics = false,
  tinyExactMaxCandidates = 48,
  includeCoverage = true,
  deferExactSecondary = null,
  deferFilterCover = null,
  secondary = 'auto',
  signal = null,
}) {
  secondary = normalizeSecondary(secondary);
  signal?.throwIfAborted();
  const cases = normalizeCases(queues);
  const requestedPrimary = primaryRequest({primary, Primary, useHiGHS});
  const direct = exactHumanQuality !== '2x2' && ['auto', 'rust'].includes(secondary) && requestedPrimary === "auto" ? maybeDirect({ board, cases, solver, useHold, candidateLimit, displayOrder }) : null;
  if (direct) return direct;

  const tinyLimit = Math.max(0, Math.floor(Number(tinyExactMaxCandidates) || 0));
  const canUseNumericPattern = typeof solver?.minimumCoverIds === "function"
    && canUsePatternEnumeration({ cases, solver });
  if (canUseNumericPattern) {
    const compact = await compactPerSaveResults({ board, cases, solver, useHold, displayOrder,
      requestedPrimary, exactHumanQuality, primary: primary ?? Primary, useHiGHS, fastStateBudget,
      fastPolicy, fastPreviewBudget, fastGraceBudget, fastDiagnostics,
       tinyExactMaxCandidates, includeCoverage, deferExactSecondary, deferFilterCover, secondary, signal });
    if (compact) return compact;
    const numeric = collectPatternPerSaveNumeric({ board, cases, solver, useHold, displayOrder });
    if (numeric) {
      const results = {};
      const idByKey = new Map(numeric.solutions.map((solution, id) => [solution.key, id]));
      for (let pi = 0; pi < displayOrder.length; pi += 1) {
        const piece = displayOrder[pi];
        const rows = numeric.rowsByPiece[pi];
        const activeRows = rows.filter((row) => row?.length);
        const candidateCount = numeric.candidateCounts[pi];
        let coverage = null;
        let minimal = null;
        let coverageCountForKey = null;

        if (exactHumanQuality !== '2x2' && ['auto', 'rust'].includes(secondary) && requestedPrimary === "auto" && activeRows.length > 0 && tinyLimit > 0 && candidateCount <= tinyLimit) {
          const exact = solver.minimumCoverIds(activeRows, numeric.solutions.length);
          if (exact && Number.isFinite(exact.count)) {
            minimal = {
              count: exact.count,
              keys: exact.selectedIds.map((id) => numeric.solutions[id].key),
              qualityVector: exact.qualityVector,
              searchedStates: exact.searchedStates ?? 0,
              primaryRequested: requestedPrimary, primaryResolved: "rust",
              backend: "rust-legacy",
              cardinalityBackend: "rust-legacy-integrated",
              qualityBackend: "rust-legacy-exact",
              qualityExact: true,
            };
            coverageCountForKey = (key) => {
              const id = idByKey.get(key);
              return id === undefined ? 0 : numeric.coverageCountsByPiece[pi][id];
            };
          }
        }

        if (activeRows.length > 0 && !minimal) {
          const converted = numericRowsToCoverage(rows, cases, numeric.solutions);
          coverage = converted.coverage;
          minimal = await minimumForFilter(coverage, {
            qualityFor: converted.qualityFor,
            solver,
            exactQuality: exactHumanQuality,
            primary: primary ?? Primary,
            useHiGHS,
            fastStateBudget,
            fastPolicy, fastPreviewBudget, fastGraceBudget, fastDiagnostics,
            tinyExactMaxCandidates, deferExactSecondary, secondary, signal,
          }, deferFilterCover);
        } else if (includeCoverage && activeRows.length > 0) {
          coverage = numericRowsToCoverage(rows, cases, numeric.solutions).coverage;
        }

        results[piece] = finishPieceResult({
          piece,
          coverage,
          successOverride: activeRows.length,
          coverageCountForKey,
          pcSuccess: numeric.pcSuccess,
          total: cases.length,
          minimal,
          byKey: numeric.byKey,
        });
      }
      return {
        board,
        queues: cases.map((entry) => entry.queue),
        total: cases.length,
        pcSuccess: numeric.pcSuccess,
        pcRate: cases.length === 0 ? null : numeric.pcSuccess / cases.length,
        results: await resolvePieceResults(results),
      };
    }
  }

  const collected = collectPerSaveData({ board, cases, solver, useHold, displayOrder });
  const results = {};
  for (const piece of displayOrder) {
    const coverage = collected.coverageByPiece.get(piece);
    const minimal = coverage.size > 0
      ? await minimumForFilter(coverage, {
        qualityFor: collected.qualityFor,
        solver,
        exactQuality: exactHumanQuality,
        primary: primary ?? Primary,
        useHiGHS,
        fastStateBudget,
        fastPolicy, fastPreviewBudget, fastGraceBudget, fastDiagnostics,
        tinyExactMaxCandidates, deferExactSecondary, secondary, signal,
      }, deferFilterCover)
      : null;
    results[piece] = finishPieceResult({
      piece,
      coverage,
      pcSuccess: collected.pcSuccess,
      total: cases.length,
      minimal,
      byKey: collected.byKey,
    });
  }
  return {
    board,
    queues: cases.map((entry) => entry.queue),
    total: cases.length,
    pcSuccess: collected.pcSuccess,
    pcRate: cases.length === 0 ? null : collected.pcSuccess / cases.length,
    results: await resolvePieceResults(results),
  };
}

async function resolvePieceResults(results) {
  if (!Object.values(results).some(value => value instanceof Promise)) return results;
  const entries = await Promise.all(Object.entries(results).map(async ([piece, value]) => [piece, await value]));
  return Object.fromEntries(entries);
}

export async function calculatePerSaveMinimalsFromBoardAsync(input) {
  const filterWorkers = input.filterWorkers ?? 0;
  if (filterWorkers !== 0 && filterWorkers !== 2) throw new RangeError('filterWorkers must be 0 or 2');
  if (filterWorkers === 2) {
    input.signal?.throwIfAborted();
    if (!(input.solver instanceof WasmPcSolver)) throw new Error('filterWorkers requires a WASM solver');
    return withFilterCoverPool({ signal: input.signal }, deferFilterCover =>
      calculatePerSaveMinimalsFromBoardInternal({ ...input, deferExactSecondary: null, deferFilterCover }));
  }
  return withSecondaryPool(input.secondaryWorkers ?? 'auto', deferExactSecondary =>
    calculatePerSaveMinimalsFromBoardInternal({ ...input, deferExactSecondary: input.solver instanceof WasmPcSolver ? deferExactSecondary : null }), { signal: input.signal });
}
