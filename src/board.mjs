export const MAX_HEIGHT = 6,
  FULL_ROW = 0x3ffn;
export const boardMask = h => (1n << BigInt(h * 10)) - 1n;
export function popcount(v) {
  let n = 0;
  while (v) {
    v &= v - 1n;
    n++;
  }
  return n;
}

export function assembledPageField(page) {
  const field = page.field;
  if (!page.operation || page.flags?.lock === false) return field;
  const copy = field.copy();
  copy.fill(page.operation);
  return copy;
}
export function scanFumenField(field, height = 4) {
  let highest = -1,
    board = 0n;
  for (let y = 22; y >= 0; y--) {
    let row = 0;
    for (let x = 0; x < 10; x++) if (field.at(x, y) !== '_') row |= 1 << x;
    if (row && highest < 0) highest = y;
    if (y < height) board = (board << 10n) | BigInt(row);
  }
  return { board, highest };
}
