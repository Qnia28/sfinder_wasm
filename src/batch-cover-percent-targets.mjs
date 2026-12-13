import { FULL_ROW, MAX_HEIGHT } from './board.mjs';
import { CELLS, PIECES, bit, assembledFieldMasks } from './batch-geometry.mjs';

// Rotation order for the topmost-leftmost decomposition.
const SHAPE_ORDER = {
  I: [0, 1],
  J: [0, 3, 2, 1],
  L: [0, 3, 2, 1],
  O: [0],
  S: [0, 1],
  T: [0, 3, 2, 1],
  Z: [0, 1],
};

function normalizeShape(cells) {
  let top = -Infinity;
  for (const [, y] of cells) if (y > top) top = y;
  let left = Infinity;
  for (const [x, y] of cells) if (y === top && x < left) left = x;
  return cells.map(([x, y]) => [x - left, y - top]);
}

const SHAPES = Object.fromEntries(
  PIECES.map((piece) => [piece, SHAPE_ORDER[piece].map((index) => normalizeShape(CELLS[piece][index]))]),
);

function maskHeight(mask) {
  return mask === 0n ? 0 : Math.floor((mask.toString(2).length - 1) / 10) + 1;
}

function stateHeight(gray, colors) {
  let all = gray;
  for (const piece of PIECES) all |= colors[piece];
  return maskHeight(all);
}

function compactMask(mask, removed, height) {
  let compacted = 0n;
  let row = 0;
  for (let y = 0; y < height; y += 1) {
    if (removed & (1 << y)) continue;
    compacted |= ((mask >> BigInt(y * 10)) & FULL_ROW) << BigInt(row * 10);
    row += 1;
  }
  return compacted;
}

function compactState(state, removed) {
  const height = state.rowMap.length;
  const rowMap = [];
  for (let y = 0; y < height; y += 1) {
    if (!(removed & (1 << y))) rowMap.push(state.rowMap[y]);
  }
  const gray = compactMask(state.gray, removed, height);
  const colors = {};
  for (const piece of PIECES) colors[piece] = compactMask(state.colors[piece], removed, height);
  rowMap.length = stateHeight(gray, colors);
  return { gray, colors, rowMap };
}

// rowMap maps current rows back to normalized rows after line clears.
function liftMask(mask, rowMap) {
  let lifted = 0n;
  for (let y = 0; y < rowMap.length; y += 1) {
    lifted |= ((mask >> BigInt(y * 10)) & FULL_ROW) << BigInt(rowMap[y] * 10);
  }
  return lifted;
}

function colorAt(colors, x, y) {
  const cell = bit(x, y);
  for (const piece of PIECES) if (colors[piece] & cell) return piece;
  return null;
}

function shapeFits(shape, x, y, piece, colors, height) {
  const cells = colors[piece];
  for (const [dx, dy] of shape) {
    const cx = x + dx;
    const cy = y + dy;
    if (cx < 0 || cx >= 10 || cy < 0 || cy >= height) return false;
    if (!(cells & bit(cx, cy))) return false;
  }
  return true;
}

function shapeMask(shape, x, y) {
  let mask = 0n;
  for (const [dx, dy] of shape) mask |= bit(x + dx, y + dy);
  return mask;
}

function remainingPieces(colors) {
  const pieces = new Set();
  for (const piece of PIECES) if (colors[piece] !== 0n) pieces.add(piece);
  return pieces;
}

function decompose(state) {
  const solutions = [];

  function scan(x0, y0, current, operations) {
    const height = current.rowMap.length;
    for (let y = y0; y >= 0; y -= 1) {
      for (let x = y === y0 ? x0 : 0; x < 10; x += 1) {
        const piece = colorAt(current.colors, x, y);
        if (!piece) continue;
        const result = check(x, y, piece, current, operations, height);
        if (result.worked) return [null, result.leftover];
      }
    }
    return [operations, null];
  }

  function check(x, y, piece, current, operations, height) {
    let worked = false;
    let leftover = null;
    for (const shape of SHAPES[piece]) {
      if (!shapeFits(shape, x, y, piece, current.colors, height)) continue;
      const workedBefore = worked;
      worked = true;
      const cells = shapeMask(shape, x, y);
      const mask = liftMask(cells, current.rowMap);
      const gray = current.gray | cells;
      const colors = { ...current.colors, [piece]: current.colors[piece] & ~cells };
      let next = { gray, colors, rowMap: current.rowMap };
      let removed = 0;
      for (let row = 0; row < height; row += 1) {
        if (((gray >> BigInt(row * 10)) & FULL_ROW) === FULL_ROW) removed |= 1 << row;
      }
      if (removed) next = compactState(next, removed);
      const nextOperations = [...operations, { piece, mask }];
      const startX = removed ? 0 : x;
      const startY = removed ? next.rowMap.length - 1 : y;
      const before = solutions.length;
      const [result, resultLeftover] = scan(startX, startY, next, nextOperations);
      leftover = resultLeftover === null ? remainingPieces(next.colors) : resultLeftover;
      if (result !== null && leftover.size === 0) {
        solutions.push(result);
      } else if (solutions.length === before) {
        if (!leftover.has(piece)) return { worked, leftover };
        worked = workedBefore;
      }
    }
    return { worked, leftover };
  }

  scan(0, state.rowMap.length - 1, state, []);
  return solutions;
}

function pageTargets(page, index) {
  const { base: gray, colors, fill } = assembledFieldMasks(page, 23);
  if (!fill) {
    throw new Error(`Fumen page ${index + 1} has no colored pieces`);
  }
  const height = maskHeight(gray | fill);
  let removed = 0;
  for (let y = 0; y < height; y += 1) {
    if (((gray >> BigInt(y * 10)) & FULL_ROW) === FULL_ROW) removed |= 1 << y;
  }
  const rowMap = Array.from({ length: height }, (_, y) => y);
  const state = compactState({ gray, colors, rowMap }, removed);
  if (state.rowMap.length > MAX_HEIGHT) throw new Error(`Fumen page ${index + 1} exceeds ${MAX_HEIGHT}-line batch domain`);
  state.rowMap = Array.from({ length: state.rowMap.length }, (_, y) => y);
  const solutions = decompose(state);
  if (!solutions.length) throw new Error(`Fumen page ${index + 1} could not be decomposed`);
  return { base: state.gray, solutions, height: state.rowMap.length };
}

export function coverPercentTargets(pages, clear) {
  if (!pages.length) throw new Error('sourceFumen contains no pages');
  const targets = [];
  for (let index = 0; index < pages.length; index += 1) {
    const { base, solutions, height } = pageTargets(pages[index], index);
    const batchHeight = Math.max(clear, height);
    for (const operations of solutions) targets.push({ base, operations, _batchHeight: batchHeight });
  }
  return targets;
}
