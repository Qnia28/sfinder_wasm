import { TETRIS_DISPLAY_ORDER } from './pc-wasm-abi.mjs';

export const DISPLAY_CHAR_INDEX = new Int8Array(128).fill(-1);
for (let i = 0; i < TETRIS_DISPLAY_ORDER.length; i += 1) {
  DISPLAY_CHAR_INDEX[TETRIS_DISPLAY_ORDER.charCodeAt(i)] = i;
}

export const BASE_MASK_TO_NIBBLES = new Uint32Array(128);
for (let mask = 0; mask < 128; mask += 1) {
  let nibbles = 0;
  for (let i = 0; i < 7; i += 1) {
    if (mask & (1 << i)) nibbles |= 1 << (i * 4);
  }
  BASE_MASK_TO_NIBBLES[mask] = nibbles;
}

export const PACKED_COUNT_OVERFLOW = 0x80000000;

export function bagMaskOf(pieces) {
  let mask = 0;
  for (const piece of pieces) {
    const code = piece.charCodeAt(0);
    const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
    if (oi >= 0) mask |= 1 << oi;
  }
  return mask;
}

export function drawnMaskOfQueue(queue, drawCount) {
  const len = queue.length;
  const start = drawCount === 0 ? 0 : (len > drawCount ? len - drawCount : 0);
  let mask = 0;
  for (let k = start; k < len; k += 1) {
    const code = queue.charCodeAt(k);
    const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
    if (oi >= 0) mask |= 1 << oi;
  }
  return mask;
}

// Packs up to 7 copies of each piece into 7 x 4-bit nibbles (display order).
// Returns -1 when any piece occurs more than 7 times.
export function packQueueCounts(queue) {
  let packed = 0;
  if (typeof queue === 'string') {
    for (let i = 0; i < queue.length; i += 1) {
      const code = queue.charCodeAt(i);
      const oi = code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
      if (oi >= 0) {
        const shift = oi << 2;
        if (((packed >>> shift) & 15) >= 7) return -1;
        packed += 1 << shift;
      }
    }
    return packed;
  }
  for (let i = 0; i < queue.length; i += 1) {
    const piece = queue[i];
    const code = typeof piece === 'string' && piece.length === 1 ? piece.charCodeAt(0) : -1;
    const oi = code >= 0 && code < 128 ? DISPLAY_CHAR_INDEX[code] : -1;
    if (oi >= 0) {
      const shift = oi << 2;
      if (((packed >>> shift) & 15) >= 7) return -1;
      packed += 1 << shift;
    }
  }
  return packed;
}

export function packUsageArray(usage) {
  let packed = 0;
  for (let oi = 0; oi < 7; oi += 1) {
    const v = usage[oi];
    if (v > 7) return -1;
    packed |= v << (oi << 2);
  }
  return packed;
}

// Computes the 21-bit (7 x 3-bit) saved multiplicity code from 7 x 4-bit nibbles.
// Returns -1 if usage exceeds queue (underflow), or -2 if any saved piece count > 7.
export function savedCodeSwar(qPacked, baseSavedMask, uPacked) {
  if ((((qPacked | 0x08888888) - uPacked) & 0x08888888) !== 0x08888888) return -1;
  const totalNibbles = (qPacked - uPacked) + BASE_MASK_TO_NIBBLES[baseSavedMask];
  if ((totalNibbles & 0x08888888) !== 0) return -2;
  return (totalNibbles & 7)
    | (((totalNibbles >>> 4) & 7) << 3)
    | (((totalNibbles >>> 8) & 7) << 6)
    | (((totalNibbles >>> 12) & 7) << 9)
    | (((totalNibbles >>> 16) & 7) << 12)
    | (((totalNibbles >>> 20) & 7) << 15)
    | (((totalNibbles >>> 24) & 7) << 18);
}

// Returns the display-order index (0..6) of the sole unused piece, or -1 if
// usage exceeds queue or the remaining piece count is not 1.
export function singleUnusedPieceIndexSwar(qPacked, uPacked) {
  const diff = (qPacked | 0x08888888) - uPacked;
  if ((diff & 0x08888888) !== 0x08888888) return -1;
  const rem = diff & 0x07777777;
  if (rem === 0 || (rem & (rem - 1)) !== 0 || (rem & 0x01111111) === 0) return -1;
  return (31 - Math.clz32(rem)) >>> 2;
}

export function prepareCompactSaveArrays(cases) {
  const count = cases.length;
  const baseSavedMasks = new Uint8Array(count);
  const packedQueueCounts = new Uint32Array(count);
  const bagMaskCache = new Map();
  let overflowAny = false;
  for (let ci = 0; ci < count; ci += 1) {
    const entry = cases[ci];
    const lastBag = entry.lastBag;
    if (!lastBag?.pieces) return null;
    let bagMask = bagMaskCache.get(lastBag);
    if (bagMask === undefined) {
      bagMask = bagMaskOf(lastBag.pieces);
      bagMaskCache.set(lastBag, bagMask);
    }
    const queue = entry.queue;
    if (typeof queue !== 'string') return null;
    baseSavedMasks[ci] = bagMask & ~drawnMaskOfQueue(queue, lastBag.drawCount);
    const packed = packQueueCounts(queue);
    if (packed < 0) {
      overflowAny = true;
      packedQueueCounts[ci] = PACKED_COUNT_OVERFLOW;
    } else {
      packedQueueCounts[ci] = packed;
    }
  }
  return { baseSavedMasks, packedQueueCounts, overflowAny };
}
