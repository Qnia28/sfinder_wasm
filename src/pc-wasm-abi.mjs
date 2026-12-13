export const DEFAULT_SOLUTION_WORD_STRIDE = 9;
export const MAX_WASM_QUEUE_LENGTH = 21;
export const U32_MAX = 0xffffffff;
export const U32_LIMIT_EXCEEDED = 0xfffffffe;
export const MAX_U32_QUALITY = U32_MAX;
export const RUST_PIECE_ORDER = "IJLOSTZ";
export const TETRIS_DISPLAY_ORDER = "TILJSZO";
export const PIECE_CODE = Object.freeze(
  Object.fromEntries([...RUST_PIECE_ORDER].map((piece, index) => [piece, index])),
);

export class PatternSearchLimitError extends RangeError {
  // Product limits match pc-core's DEFAULT_DAG_LIMITS; only research builds can override them.
  constructor({ maxNodes = 36_000_000, maxEdges = 120_000_000 } = {}) {
    super(`Pattern search exceeded the DAG limit (${maxNodes} nodes or ${maxEdges} edges). ` +
      "Shorten the pattern or fill more cells on the board.");
    this.name = "PatternSearchLimitError";
    this.code = "PATTERN_DAG_LIMIT";
    this.details = { maxNodes, maxEdges };
  }
}

const PIECE_CODE_BY_CHAR = new Int8Array(128).fill(-1);
for (const [piece, code] of Object.entries(PIECE_CODE)) {
  PIECE_CODE_BY_CHAR[piece.charCodeAt(0)] = code;
}

export function wasmU32(value) {
  return Number(value) >>> 0;
}

export async function bytesFor(url) {
  if (typeof process !== "undefined" && process.versions?.node) {
    const moduleName = "node:fs/promises";
    const { readFile } = await import(/* @vite-ignore */ moduleName);
    return new Uint8Array(await readFile(url));
  }
  const response = await fetch(url);
  if (!response.ok) throw new Error(`fetch ${url}: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

export function pieceFromRustCode(code) {
  return Number.isInteger(code) && code >= 0 && code < RUST_PIECE_ORDER.length
    ? RUST_PIECE_ORDER[code]
    : null;
}

// Canonical ASCII ordering shared by optimization tie-breaking and output ordering.
export const compareStableKeys = (a, b) => a < b ? -1 : a > b ? 1 : 0;

export function assertQualityProvider(qualityFor) {
  if (qualityFor !== null && typeof qualityFor !== "function") {
    throw new TypeError("qualityFor must be a function or null");
  }
  return qualityFor;
}

export function requirePositiveQuality(value, { key = null, caseId = null, label = "quality" } = {}) {
  const where = key === null && caseId === null ? "" : ` for ${String(caseId)} / ${String(key)}`;
  if (typeof value !== "number") {
    throw new TypeError(`${label} must be an integer number in 1..${MAX_U32_QUALITY}${where}; got ${String(value)}`);
  }
  if (!Number.isInteger(value) || value < 1 || value > MAX_U32_QUALITY) {
    throw new RangeError(`${label} must be an integer number in 1..${MAX_U32_QUALITY}${where}; got ${String(value)}`);
  }
  return value;
}

export function queueBits(queue, queueLabel = "queue") {
  if (queue.length > MAX_WASM_QUEUE_LENGTH) {
    throw new Error(`${queueLabel} length ${queue.length} exceeds ${MAX_WASM_QUEUE_LENGTH}`);
  }
  let bits = 0n;
  if (typeof queue === "string") {
    for (let index = 0; index < queue.length; index += 1) {
      const code = queue.charCodeAt(index);
      const value = code < 128 ? PIECE_CODE_BY_CHAR[code] : -1;
      if (value < 0) throw new Error(`bad piece ${queue[index]}`);
      bits |= BigInt(value) << BigInt(index * 3);
    }
    return bits;
  }
  for (let index = 0; index < queue.length; index += 1) {
    const value = PIECE_CODE[queue[index]];
    if (value === undefined) throw new Error(`bad piece ${queue[index]}`);
    bits |= BigInt(value) << BigInt(index * 3);
  }
  return bits;
}

export function packQueuesIntoU32(queues, queueU32, lengthU8) {
  for (let qi = 0; qi < queues.length; qi += 1) {
    const queue = queues[qi];
    const len = queue.length;
    if (len > MAX_WASM_QUEUE_LENGTH) throw new Error(`queue length ${len} exceeds ${MAX_WASM_QUEUE_LENGTH}`);
    const base = qi << 1;
    if (typeof queue !== "string") {
      const bits = queueBits(queue);
      queueU32[base] = Number(bits & 0xffffffffn);
      queueU32[base + 1] = Number(bits >> 32n);
      lengthU8[qi] = len;
      continue;
    }
    let lo = 0;
    let hi = 0;
    const loLimit = len < 10 ? len : 10;
    for (let i = 0; i < loLimit; i += 1) {
      const code = queue.charCodeAt(i);
      const val = code < 128 ? PIECE_CODE_BY_CHAR[code] : -1;
      if (val < 0) throw new Error(`bad piece ${queue[i]}`);
      lo |= val << (i * 3);
    }
    if (len > 10) {
      const c10 = queue.charCodeAt(10);
      const v10 = c10 < 128 ? PIECE_CODE_BY_CHAR[c10] : -1;
      if (v10 < 0) throw new Error(`bad piece ${queue[10]}`);
      lo |= (v10 & 3) << 30;
      hi = v10 >>> 2;
      for (let i = 11; i < len; i += 1) {
        const code = queue.charCodeAt(i);
        const val = code < 128 ? PIECE_CODE_BY_CHAR[code] : -1;
        if (val < 0) throw new Error(`bad piece ${queue[i]}`);
        hi |= val << (i * 3 - 32);
      }
    }
    queueU32[base] = lo >>> 0;
    queueU32[base + 1] = hi >>> 0;
    lengthU8[qi] = len;
  }
}

export function solutionKey(masks) {
  return masks.map((mask) => mask.toString(16)).join(":");
}
