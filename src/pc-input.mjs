import { decoder } from "./vendor/tetris-fumen/index.mjs";
import { assembledPageField, scanFumenField, popcount } from "./board.mjs";
import { expandPattern, parsePattern, PatternExpansionError } from "./pattern.mjs";

function formatClearHeight(clear) {
  if (typeof clear === "number") return String(clear);
  const value = typeof clear === "bigint" ? String(clear) : JSON.stringify(clear);
  return `${value} (${typeof clear})`;
}

export class UnsupportedClearHeightError extends Error {
  constructor(clear) {
    super(`unsupported clear height ${formatClearHeight(clear)}; expected integer 2..6`);
    this.name = "UnsupportedClearHeightError";
  }
}

export class UnsupportedBoardHeightError extends Error {
  constructor(height) {
    super(`unsupported board height ${height}`);
    this.name = "UnsupportedBoardHeightError";
  }
}

export class BoardExceedsClearHeightError extends Error {
  constructor(height, clear) {
    super(`board height ${height} exceeds clear ${clear}`);
    this.name = "BoardExceedsClearHeightError";
  }
}

export function validateClearHeight(clear = 4) {
  if (!Number.isInteger(clear) || clear < 2 || clear > 6) {
    throw new UnsupportedClearHeightError(clear);
  }
  return clear;
}

export function validateBooleanOption(name, value) {
  if (value !== undefined && typeof value !== "boolean") {
    throw new RangeError(`option '${name}' must be a boolean, got ${typeof value}`);
  }
}

export function decodeSourceFumen(sourceFumen) {
  if (typeof sourceFumen !== "string" || !sourceFumen.trim()) {
    const got = sourceFumen === null ? "null" : typeof sourceFumen === "string" ? "empty string" : typeof sourceFumen;
    throw new TypeError(`sourceFumen must be a non-empty string, got ${got}`);
  }
  let pages;
  try {
    pages = decoder.decode(sourceFumen);
  } catch (error) {
    if (/#\d+:\d+$/.test(sourceFumen.trim())) {
      throw new Error(`${error.message} (page range suffix #start:end is not supported)`);
    }
    throw error;
  }
  if (!pages.length) throw new Error("sourceFumen contains no pages");
  return pages;
}

export function decodeAndValidate(sourceFumen, clear = 4) {
  validateClearHeight(clear);
  const page = decodeSourceFumen(sourceFumen)[0];
  const field = assembledPageField(page);
  const { board, highest } = scanFumenField(field, clear);
  if (highest >= 6) throw new UnsupportedBoardHeightError(highest + 1);
  if (highest >= clear) throw new BoardExceedsClearHeightError(highest + 1, clear);
  return { page, board };
}

export function pcCellCounts(board, clear) {
  const occupiedCells = popcount(board);
  const remainingCells = clear * 10 - occupiedCells;
  return { occupiedCells, remainingCells, piecesNeeded: remainingCells / 4 };
}

export function validatePcBoardAndPatternDepth(board, clear, depth, { allowFilled = false } = {}) {
  const { remainingCells: empty, piecesNeeded } = pcCellCounts(board, clear);
  if (empty <= 0 && !allowFilled) {
    throw new RangeError(`Board has no empty cells to complete a ${clear}-line PC: EmptyCount=${empty}`);
  }
  if (empty % 4 !== 0) {
    throw new RangeError(`Empty block in field should be multiples of 4: EmptyCount=${empty}`);
  }
  if (depth < piecesNeeded) {
    throw new RangeError(`Should specify equal to or more than ${piecesNeeded} pieces: CurrentPieces=${depth}`);
  }
  return piecesNeeded;
}

export function withPcPattern(pattern, { board, clear, useHold, allowCountMode = false }, run) {
  const { depth } = parsePattern(pattern);
  const piecesNeeded = validatePcBoardAndPatternDepth(board, clear, depth);
  try {
    return run(piecesNeeded, depth);
  } catch (error) {
    if (!(error instanceof PatternExpansionError)) throw error;
    const needed = piecesNeeded + (useHold ? 1 : 0);
    if (depth <= needed) throw error;
    const hint = `this ${clear}-line board needs at most ${needed} pieces${useHold ? ' with Hold' : ''}; shorten the pattern${allowCountMode ? " or use outputMode: 'count'" : ''}`;
    throw new PatternExpansionError(error.limit, hint);
  }
}

export function pcGeometry(sourceFumen, clear = 4) {
  const { page, board } = decodeAndValidate(sourceFumen, clear);
  const counts = pcCellCounts(board, clear);
  if (counts.remainingCells <= 0 || counts.remainingCells % 4 !== 0) {
    throw new Error(`current board cannot complete a ${clear}-line PC`);
  }
  return { page, board, ...counts };
}

export function exactQueue(pattern, expectedLength, requestName = "single-queue solve") {
  const queues = expandPattern(pattern);
  if (queues.length !== 1) throw new Error(`${requestName} requires one exact queue`);
  const queue = queues[0];
  if (queue.length !== expectedLength) {
    throw new Error(
      `queue length is incompatible with this board: expected ${expectedLength}, got ${queue.length}`,
    );
  }
  return queue;
}
