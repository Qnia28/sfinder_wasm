import { visitCaseSolutions } from "./pc-enumeration-engine.mjs";
import { expandPatternSaveInputs, normalizeFinderPattern } from "./pattern.mjs";
import { decodeAndValidate, withBoardPatternLimitHint } from "./pc-input.mjs";
import { popcount } from "./board.mjs";
import { RUST_PIECE_ORDER, TETRIS_DISPLAY_ORDER } from "./pc-wasm-abi.mjs";
import {
  BASE_MASK_TO_NIBBLES,
  DISPLAY_CHAR_INDEX,
  bagMaskOf,
  drawnMaskOfQueue,
  packQueueCounts,
  packUsageArray,
  savedCodeSwar,
  singleUnusedPieceIndexSwar,
} from "./save-swar.mjs";
import {
  compareExactSaveStrings,
  compileSaveOutcomeCodePredicate,
  compileSaveOutcomeMaskExpression,
  parseSaveExpressionSpec,
  prepareSolutionPieceCounts,
  saveMaskToString,
  saveMultiplicityCodeToString,
  tetrisSortExact,
} from "./saves.mjs";

const RUST_TO_DISPLAY_SHIFT = Int8Array.from(
  [...TETRIS_DISPLAY_ORDER],
  (piece) => 4 * RUST_PIECE_ORDER.indexOf(piece),
);

function splitWantedSaveExpressions(value) {
  const source = String(value ?? "");
  const parts = [];
  let start = 0;
  let inRegex = false;
  let inAlias = false;
  let escaped = false;

  for (let index = 0; index < source.length; index += 1) {
    const char = source[index];
    if (inAlias) {
      if (char === ",") {
        const part = source.slice(start, index).trim();
        if (part) parts.push(part);
        start = index + 1;
        inAlias = false;
      }
      continue;
    }
    if (escaped) { escaped = false; continue; }
    if (char === "\\") { escaped = true; continue; }
    if (char === "/") { inRegex = !inRegex; continue; }
    if (char === "#" && !inRegex) { inAlias = true; continue; }
    if (char === "," && !inRegex) {
      const part = source.slice(start, index).trim();
      if (part) parts.push(part);
      start = index + 1;
    }
  }

  const tail = source.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

function prepareFlatSaveInputs(expanded) {
  const count = expanded.total;
  const queues = new Array(count);
  const baseSavedMasks = new Uint8Array(count);
  const packedQueueCounts = new Uint32Array(count);
  let flatQueueCounts = null;
  let allSameLen = true;
  let commonLen = -1;
  let ci = 0;

  for (const branch of expanded.branches) {
    const lastBag = branch.lastBag;
    const branchQueues = branch.queues;
    if (!lastBag) {
      if (branchQueues.length > 0) {
        throw new Error(`save analysis branch ${branch.branchIndex + 1} does not end in a bag token`);
      }
      continue;
    }
    const bagMask = bagMaskOf(lastBag.pieces);
    const drawCount = lastBag.drawCount;
    for (let bi = 0; bi < branchQueues.length; bi += 1) {
      const queue = branchQueues[bi];
      const i = ci++;
      queues[i] = queue;
      const len = queue.length;
      if (commonLen < 0) commonLen = len;
      else if (commonLen !== len) allSameLen = false;
      baseSavedMasks[i] = bagMask & ~drawnMaskOfQueue(queue, drawCount);

      if (!flatQueueCounts) {
        const packed = packQueueCounts(queue);
        if (packed >= 0) {
          packedQueueCounts[i] = packed;
        } else {
          flatQueueCounts = new Uint16Array(count * 7);
          for (let prev = 0; prev < i; prev += 1) {
            const p = packedQueueCounts[prev];
            const base = prev * 7;
            for (let oi = 0; oi < 7; oi += 1) flatQueueCounts[base + oi] = (p >>> (oi << 2)) & 15;
          }
          const base = i * 7;
          for (let k = 0; k < len; k += 1) {
            const code = queue.charCodeAt(k);
            const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
            if (oi >= 0) flatQueueCounts[base + oi] += 1;
          }
        }
      } else {
        const base = i * 7;
        for (let k = 0; k < len; k += 1) {
          const code = queue.charCodeAt(k);
          const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
          if (oi >= 0) flatQueueCounts[base + oi] += 1;
        }
      }
    }
  }
  return {
    queues,
    baseSavedMasks,
    packedQueueCounts: flatQueueCounts ? null : packedQueueCounts,
    flatQueueCounts,
    allSameLen,
    commonLen,
  };
}

function materializeSaveCases(expanded) {
  const cases = new Array(expanded.total);
  let cursor = 0;
  for (const branch of expanded.branches) {
    for (let i = 0; i < branch.queues.length; i += 1) {
      cases[cursor++] = {
        caseId: `${branch.branchIndex}:${i}`,
        queue: branch.queues[i],
        branchIndex: branch.branchIndex,
        branchPattern: branch.branchPattern,
        lastBag: branch.lastBag,
        observedBag: branch.observedBag,
      };
    }
  }
  return cases;
}

function unusedBitFallback(flatQueueCounts, caseIndex, usage) {
  const base = caseIndex * 7;
  let saved = -1;
  let total = 0;
  for (let oi = 0; oi < 7; oi += 1) {
    const remaining = flatQueueCounts[base + oi] - usage[oi];
    if (remaining < 0) throw new Error(`solution uses more ${TETRIS_DISPLAY_ORDER[oi]} pieces than queue provides`);
    if (remaining) { total += remaining; saved = oi; }
  }
  if (total !== 1) throw new Error(`expected exactly one saved piece, got ${total}`);
  return saved;
}

function throwPackedUnusedError(qPacked, uPacked) {
  let total = 0;
  for (let oi = 0; oi < 7; oi += 1) {
    const shift = oi << 2;
    const remaining = ((qPacked >>> shift) & 15) - ((uPacked >>> shift) & 15);
    if (remaining < 0) throw new Error(`solution uses more ${TETRIS_DISPLAY_ORDER[oi]} pieces than queue provides`);
    total += remaining;
  }
  throw new Error(`expected exactly one saved piece, got ${total}`);
}

function savedCodeFallback(flatQueueCounts, baseSavedMask, caseIndex, usage) {
  const base = caseIndex * 7;
  let code = 0;
  for (let oi = 0; oi < 7; oi += 1) {
    const remaining = flatQueueCounts[base + oi] - usage[oi];
    if (remaining < 0) throw new Error(`solution uses more ${TETRIS_DISPLAY_ORDER[oi]} pieces than queue provides`);
    const count = ((baseSavedMask & (1 << oi)) ? 1 : 0) + remaining;
    if (count > 7) {
      let exact = "";
      for (let i = 0; i < 7; i += 1) {
        const unused = flatQueueCounts[base + i] - usage[i];
        if (unused < 0) throw new Error(`solution uses more ${TETRIS_DISPLAY_ORDER[i]} pieces than queue provides`);
        exact += TETRIS_DISPLAY_ORDER[i].repeat(unused + ((baseSavedMask & (1 << i)) ? 1 : 0));
      }
      return exact;
    }
    code |= count << (oi * 3);
  }
  return code;
}

function savedCodePacked(qPacked, baseSavedMask, uPacked) {
  const code = savedCodeSwar(qPacked, baseSavedMask, uPacked);
  if (code >= 0) return code;
  if (code === -1) {
    for (let oi = 0; oi < 7; oi += 1) {
      const shift = oi << 2;
      if (((qPacked >>> shift) & 15) < ((uPacked >>> shift) & 15)) {
        throw new Error(`solution uses more ${TETRIS_DISPLAY_ORDER[oi]} pieces than queue provides`);
      }
    }
  }
  const totalNibbles = (qPacked - uPacked) + BASE_MASK_TO_NIBBLES[baseSavedMask];
  let exact = "";
  for (let oi = 0; oi < 7; oi += 1) {
    const count = (totalNibbles >>> (oi << 2)) & 15;
    if (count) exact += TETRIS_DISPLAY_ORDER[oi].repeat(count);
  }
  return exact;
}

export function calculateSaves({
  sourceFumen,
  pattern,
  wantedSave,
  clear = 4,
  solver,
  useHold = true,
}) {
  const { board } = decodeAndValidate(sourceFumen, clear);
  const normalizedPattern = normalizeFinderPattern(pattern);
  const expanded = withBoardPatternLimitHint(pattern, { board, clear, useHold }, () => expandPatternSaveInputs(pattern));
  const {
    queues,
    baseSavedMasks,
    packedQueueCounts,
    flatQueueCounts,
    allSameLen,
    commonLen,
  } = prepareFlatSaveInputs(expanded);
  const total = queues.length;

  const requested = Array.isArray(wantedSave)
    ? wantedSave.map((value) => String(value).trim()).filter(Boolean)
    : splitWantedSaveExpressions(wantedSave);
  const allMode = requested.length === 0 || (requested.length === 1 && requested[0].toUpperCase() === "ALL");
  if (requested.length > 1 && requested.some((value) => value.toUpperCase() === "ALL")) {
    throw new SyntaxError("Wanted Saves: ALL cannot be combined with save expressions");
  }
  const saveSpecs = allMode ? [] : requested.map(parseSaveExpressionSpec);
  // Placement count uses the ORIGINAL occupied cells, including complete rows,
  // matching save_outcomes_pattern_packed; search normalizes rows separately.
  const required = (clear * 10 - popcount(board)) / 4;
  const masks = required > 0 && Number.isInteger(required)
    && (total === 0 || (allSameLen && commonLen === required + 1)) ? new Uint8Array(total) : null;
  const codePredicates = !masks && !allMode
    ? saveSpecs.map((spec) => compileSaveOutcomeCodePredicate(spec.expression))
    : null;
  const maskFactories = masks ? saveSpecs.map((spec) => compileSaveOutcomeMaskExpression(spec.expression)) : null;

  const packed = solver.saveOutcomesPattern?.(board, queues, useHold);
  let outcomeLists = null;
  let outcomeCodes = null;
  if (packed != null) {
    if (!masks) outcomeLists = Array.from({ length: total }, () => []);
    const usage = new Uint8Array(7);
    for (let offset = 0; offset < packed.length;) {
      const counts = packed[offset++];
      const length = packed[offset++];
      const end = offset + length;
      let uPacked = 0;
      for (let oi = 0; oi < 7; oi += 1) {
        const v = (counts >>> RUST_TO_DISPLAY_SHIFT[oi]) & 15;
        usage[oi] = v;
        uPacked |= v << (oi << 2);
      }
      const canSwar = packedQueueCounts !== null && (uPacked & 0x08888888) === 0;
      if (masks) {
        if (canSwar) {
          for (; offset < end; offset += 1) {
            const ci = packed[offset];
            const q = packedQueueCounts[ci];
            const oi = singleUnusedPieceIndexSwar(q, uPacked);
            if (oi < 0) throwPackedUnusedError(q, uPacked);
            masks[ci] |= 1 << oi;
          }
        } else {
          for (; offset < end; offset += 1) {
            const ci = packed[offset];
            masks[ci] |= 1 << unusedBitFallback(flatQueueCounts, ci, usage);
          }
        }
      } else if (canSwar) {
        for (; offset < end; offset += 1) {
          const ci = packed[offset];
          outcomeLists[ci].push(savedCodePacked(packedQueueCounts[ci], baseSavedMasks[ci], uPacked));
        }
      } else {
        for (; offset < end; offset += 1) {
          const ci = packed[offset];
          outcomeLists[ci].push(savedCodeFallback(flatQueueCounts, baseSavedMasks[ci], ci, usage));
        }
      }
    }
  } else {
    if (!masks) outcomeCodes = Array.from({ length: total }, () => new Set());
    const cases = materializeSaveCases(expanded);
    const usageByKey = new Map();
    visitCaseSolutions({
      board,
      cases,
      solver,
      useHold,
      collectByKey: false,
      trackCaseSolutions: false,
      visit: (_entry, caseIndex, solution) => {
        let info = usageByKey.get(solution.key);
        if (!info) {
          const usage = prepareSolutionPieceCounts(solution);
          info = { usage, uPacked: packUsageArray(usage) };
          usageByKey.set(solution.key, info);
        }
        const canSwar = packedQueueCounts !== null && info.uPacked >= 0;
        if (masks) {
          if (canSwar) {
            const q = packedQueueCounts[caseIndex];
            const oi = singleUnusedPieceIndexSwar(q, info.uPacked);
            if (oi < 0) throwPackedUnusedError(q, info.uPacked);
            masks[caseIndex] |= 1 << oi;
          } else {
            masks[caseIndex] |= 1 << unusedBitFallback(flatQueueCounts, caseIndex, info.usage);
          }
        } else if (canSwar) {
          outcomeCodes[caseIndex].add(savedCodePacked(packedQueueCounts[caseIndex], baseSavedMasks[caseIndex], info.uPacked));
        } else {
          outcomeCodes[caseIndex].add(savedCodeFallback(flatQueueCounts, baseSavedMasks[caseIndex], caseIndex, info.usage));
        }
      },
    });
  }

  const baseResult = { normalizedPattern, pattern, total };
  const saveStrings = new Map();
  const cachedSaveString = (code) => {
    let save = saveStrings.get(code);
    if (save === undefined) {
      save = saveMultiplicityCodeToString(code);
      saveStrings.set(code, save);
    }
    return save;
  };
  // At most 128 last-bag base masks, each with seven exact (possibly repeated
  // piece) strings and per-expression 128-state lazy result tables.
  const dictionaries = new Array(128);
  const exprCount = maskFactories ? maskFactories.length : 0;
  const dictionaryForMask = (baseMask) => {
    let dictionary = dictionaries[baseMask];
    if (!dictionary) {
      const base = saveMaskToString(baseMask);
      const saves = [...TETRIS_DISPLAY_ORDER].map((piece) => tetrisSortExact(base + piece));
      const evaluate = maskFactories ? maskFactories.map((bind) => bind(saves)) : null;
      const memo = exprCount ? Array.from({ length: exprCount }, () => new Int8Array(128).fill(-1)) : null;
      dictionary = { saves, evaluate, memo };
      dictionaries[baseMask] = dictionary;
    }
    return dictionary;
  };

  if (allMode) {
    let success = 0;
    const failedQueues = [];
    const counts = new Map();
    if (masks) {
      const hist = new Uint32Array(128 * 128);
      for (let i = 0; i < total; i += 1) {
        const m = masks[i];
        if (m !== 0) {
          success += 1;
          hist[(baseSavedMasks[i] << 7) | m] += 1;
        } else {
          failedQueues.push(queues[i]);
        }
      }
      for (let key = 0; key < 16384; key += 1) {
        const n = hist[key];
        if (n === 0) continue;
        const baseMask = key >>> 7;
        const m = key & 127;
        const saves = dictionaryForMask(baseMask).saves;
        for (let bit = 0; bit < 7; bit += 1) {
          if (m & (1 << bit)) {
            const save = saves[bit];
            counts.set(save, (counts.get(save) ?? 0) + n);
          }
        }
      }
    } else if (outcomeLists) {
      for (let i = 0; i < total; i += 1) {
        const codes = outcomeLists[i];
        if (codes.length) {
          success += 1;
          for (let j = 0; j < codes.length; j += 1) {
            const save = cachedSaveString(codes[j]);
            counts.set(save, (counts.get(save) ?? 0) + 1);
          }
        } else {
          failedQueues.push(queues[i]);
        }
      }
    } else {
      for (let i = 0; i < total; i += 1) {
        const codes = outcomeCodes[i];
        if (codes.size) {
          success += 1;
          for (const code of codes) {
            const save = cachedSaveString(code);
            counts.set(save, (counts.get(save) ?? 0) + 1);
          }
        } else {
          failedQueues.push(queues[i]);
        }
      }
    }
    return {
      ...baseResult,
      success,
      failed: failedQueues.length,
      failedQueues,
      percent: total ? 100 * success / total : 0,
      saveResults: [...counts]
        .sort(([a], [b]) => compareExactSaveStrings(a, b))
        .map(([save, count]) => ({
          save,
          success: count,
          total,
          percent: total ? 100 * count / total : 0,
        })),
    };
  }

  const stats = saveSpecs.map((spec) => ({
    saveExpression: spec.expression,
    saveAlias: spec.alias,
    saveLabel: spec.label,
    success: 0,
    failedQueues: [],
  }));

  if (masks) {
    for (let i = 0; i < total; i += 1) {
      const m = masks[i];
      const dictionary = dictionaryForMask(baseSavedMasks[i]);
      const memo = dictionary.memo;
      for (let e = 0; e < exprCount; e += 1) {
        let hit = memo[e][m];
        if (hit < 0) {
          hit = dictionary.evaluate[e](m) ? 1 : 0;
          memo[e][m] = hit;
        }
        if (hit) stats[e].success += 1;
        else stats[e].failedQueues.push(queues[i]);
      }
    }
  } else {
    const predCount = codePredicates.length;
    for (let i = 0; i < total; i += 1) {
      const codes = outcomeLists ? outcomeLists[i] : [...outcomeCodes[i]];
      for (let e = 0; e < predCount; e += 1) {
        if (codePredicates[e](codes, cachedSaveString)) stats[e].success += 1;
        else stats[e].failedQueues.push(queues[i]);
      }
    }
  }

  const wantedSaveResults = stats.map((entry) => ({
    ...entry,
    total,
    failed: entry.failedQueues.length,
    percent: total ? 100 * entry.success / total : 0,
  }));

  if (wantedSaveResults.length === 1) return { ...baseResult, ...wantedSaveResults[0] };
  return { ...baseResult, wantedSaveResults };
}
