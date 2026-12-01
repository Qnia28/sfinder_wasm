import { PIECE_CODE } from "./piece-order.mjs";

export const DEFAULT_SOLUTION_WORD_STRIDE = 9;
export const U32_MAX = 0xffffffff;

const PIECE_CODE_BY_CHAR = new Int8Array(128).fill(-1);
for (const [piece, code] of Object.entries(PIECE_CODE)) {
  PIECE_CODE_BY_CHAR[piece.charCodeAt(0)] = code;
}

export function wasmU32(value) {
  return Number(value) >>> 0;
}

export function queueBits(queue) {
  if (queue.length > 21) throw new Error(`queue length ${queue.length} exceeds 21`);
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
    if (len > 21) throw new Error(`queue length ${len} exceeds 21`);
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
