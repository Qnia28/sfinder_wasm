import { mirrorMask } from './batch-geometry.mjs';

const MIRROR_PIECE = { J: 'L', L: 'J', S: 'Z', Z: 'S', I: 'I', O: 'O', T: 'T' };

export function normalizeCoverMode(mode = 'normal') {
  const m = String(mode).trim().toLowerCase().replaceAll('_', '-');
  const map = {
    normal: 'normal',
    tetris: 'tetris',
    'tetris-end': 'tetris-end',
    tetrisend: 'tetris-end',
    '1l': '1l',
    '1line': '1l',
    '1lines': '1l',
    '1l-or-pc': '1l-or-pc',
    '1line-or-pc': '1l-or-pc',
    '1lines-or-pc': '1l-or-pc',
    '2l': '2l',
    '2line': '2l',
    '2lines': '2l',
    '2l-or-pc': '2l-or-pc',
    '2line-or-pc': '2l-or-pc',
    '2lines-or-pc': '2l-or-pc',
    '3l': '3l',
    '3line': '3l',
    '3lines': '3l',
    '3l-or-pc': '3l-or-pc',
    '3line-or-pc': '3l-or-pc',
    '3lines-or-pc': '3l-or-pc',
    '4l': '4l',
    '4line': '4l',
    '4lines': '4l',
    '4l-or-pc': '4l-or-pc',
    '4line-or-pc': '4l-or-pc',
    '4lines-or-pc': '4l-or-pc'
  };
  if (map[m]) return map[m];
  const spinMap = {
    b2b: 'b2b',
    any: 'tsm',
    'any-tspin': 'tsm',
    anytspin: 'tsm',
    tsm: 'tsm',
    tspinm: 'tsm',
    tss: 'tss',
    tspin1: 'tss',
    tsd: 'tsd',
    tspin2: 'tsd',
    tst: 'tst',
    tspin3: 'tst'
  };
  if (spinMap[m]) return spinMap[m];
  throw new Error(`unsupported cover mode '${mode}'`)
}

export function mirrorOperations(base, operations, height = 4) {
  return {
    base: mirrorMask(base, height),
    operations: operations.map(op => ({
      piece: MIRROR_PIECE[op.piece],
      mask: mirrorMask(op.mask, height)
    }))
  }
}
