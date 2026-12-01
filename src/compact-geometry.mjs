import { TETRIS_DISPLAY_ORDER, RUST_PIECE_ORDER } from './piece-order.mjs';

function popcount32(n) {
  n -= (n >>> 1) & 0x55555555;
  n = (n & 0x33333333) + ((n >>> 2) & 0x33333333);
  return Math.imul((n + (n >>> 4)) & 0x0f0f0f0f, 0x01010101) >>> 24;
}

const pieceIndices = [...TETRIS_DISPLAY_ORDER].map(piece => RUST_PIECE_ORDER.indexOf(piece));

// The compact buffers belong to this request, independently of later WASM calls.
export function compactGeometry(compact) {
  const { count, geometry, stride } = compact;
  const keys = new Array(count);
  for (let si = 0; si < count; si += 1) {
    const base = si * stride;
    let key = '';
    for (let pi = 0; pi < 7; pi += 1) {
      const lo = geometry[base + pi * 2];
      const hi = geometry[base + pi * 2 + 1];
      const hex = hi ? hi.toString(16) + lo.toString(16).padStart(8, '0') : lo.toString(16);
      key = pi === 0 ? hex : `${key}:${hex}`;
    }
    keys[si] = key;
  }

  let index = null;
  const materialized = new Map();

  return {
    keys,
    usage(si) {
      const start = si * stride;
      const out = new Uint8Array(7);
      for (let di = 0; di < 7; di += 1) {
        const pi = pieceIndices[di];
        out[di] = (popcount32(geometry[start + pi * 2]) + popcount32(geometry[start + pi * 2 + 1])) >>> 2;
      }
      return out;
    },
    usagePacked(si) {
      const start = si * stride;
      let packed = 0;
      for (let di = 0; di < 7; di += 1) {
        const pi = pieceIndices[di];
        const count = (popcount32(geometry[start + pi * 2]) + popcount32(geometry[start + pi * 2 + 1])) >>> 2;
        packed |= count << (di * 4);
      }
      return packed;
    },
    byKey: {
      get(key) {
        if (materialized.has(key)) return materialized.get(key);
        if (!index) {
          index = new Map();
          for (let id = 0; id < count; id += 1) index.set(keys[id], id);
        }
        const si = index.get(key);
        if (si === undefined) return undefined;
        const start = si * stride;
        const masks = new Array(7);
        for (let pi = 0; pi < 7; pi += 1) {
          masks[pi] = BigInt(geometry[start + pi * 2]) | (BigInt(geometry[start + pi * 2 + 1]) << 32n);
        }
        const solution = { key, masks, orderCount: geometry[start + 14], saved: geometry[start + 16] };
        materialized.set(key, solution);
        return solution;
      },
    },
  };
}
