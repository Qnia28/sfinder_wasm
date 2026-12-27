import { FULL_ROW, MAX_HEIGHT } from './board.mjs';
import { assembledFieldMasks, partitionColoredMasks, PIECES } from './batch-geometry.mjs';
import { mirrorOperations } from './batch-orders.mjs';
import { solutionFromOps } from './batch-setup.mjs';

function removeGrayLines(masks) {
  // Remove initially complete gray rows before applying the six-row height limit.
  for (let shift = 220n; shift >= 0n; shift -= 10n) {
    if (((masks.base >> shift) & FULL_ROW) !== FULL_ROW) continue;
    const below = (1n << shift) - 1n;
    const drop = mask => (mask & below) | ((mask >> (shift + 10n)) << shift);
    masks.base = drop(masks.base);
    masks.fill = drop(masks.fill);
    for (const piece of PIECES) masks.colors[piece] = drop(masks.colors[piece]);
  }
}

export function coverPercentTargets(pages, clear, mirror) {
  if (!pages.length) throw new Error('sourceFumen contains no pages');
  const drawings = new Map();
  function addDrawing(base, partitions, height, drawingMirror) {
    const operations = partitions[0];
    const solution = solutionFromOps(operations);
    const key = `${base}:${solution.key}`;
    // Identical completed drawings have the same exhaustive partition set,
    // even when one came from a mirror. Keep the original flag convention.
    const existing = drawings.get(key);
    if (existing) {
      existing.drawingMirror = drawingMirror;
      return;
    }
    drawings.set(key, {
      base, operations, solution, drawingMirror, _batchHeight: height,
      ...(partitions.length > 1 ? { _partitions: partitions } : {}),
    });
  }
  for (const [index, page] of pages.entries()) {
    const masks = assembledFieldMasks(page, 23);
    if (!masks.fill) throw new Error(`Fumen page ${index + 1} has no colored pieces`);
    removeGrayLines(masks);
    const height = Math.max(clear, Math.ceil((masks.base | masks.fill).toString(2).length / 10));
    if (height > MAX_HEIGHT) throw new Error(`Fumen page ${index + 1} exceeds ${MAX_HEIGHT}-line batch domain`);
    const partitions = partitionColoredMasks(masks, height);
    if (!partitions.length) throw new Error(`Fumen page ${index + 1} could not be decomposed`);
    addDrawing(masks.base, partitions, height, false);
    if (mirror) {
      const reflected = partitions.map(ops => mirrorOperations(masks.base, ops, height));
      addDrawing(reflected[0].base, reflected.map(t => t.operations), height, true);
    }
  }
  return [...drawings.values()];
}
