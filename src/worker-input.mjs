const keys = (...options) => Object.freeze(['sourceFumen', 'pattern', 'clear', 'useHold', ...options]);
const singleQueue = keys('title');
const quality = ['sizeSolver', 'quality', 'qualitySolver', 'qualityTuning', 'telemetry'];

export const PC_INPUT_KEYS = Object.freeze({
  path: keys(),
  chance: keys('outputMode', 'maxBatchPrefixes'),
  saves: keys('wantedSave'),
  minimals: keys('wantedSave', 'sizeTimeLimitMs', ...quality),
  'per-save-minimals': keys('title', ...quality, 'qualityWorkers'),
  'solve-one': singleQueue,
  'solve-all': singleQueue,
  'per-save-all': singleQueue,
});

const cover = ['mode', 'mirror', 'outputMode', 'maxBatchPrefixes'];
const congruent = ['blueGarbage', 'maxSolutions'];

export const BATCH_INPUT_KEYS = Object.freeze({
  cover: keys(...cover),
  'cover-percent': keys(...cover, 'coverPattern', 'percentPattern'),
  congruent: keys(...congruent),
  'congruent-cover': keys(...cover, ...congruent),
});

export function validateWorkerInput(table, kind, input) {
  if (typeof kind !== 'string' || !Object.hasOwn(table, kind)) {
    const label = table === PC_INPUT_KEYS ? 'request' : 'batch request';
    throw new Error(`unknown ${label} ${kind}`);
  }
  if (input === null || typeof input !== 'object' || Array.isArray(input)) {
    throw new TypeError('request input must be a plain object');
  }
  const allowed = table[kind];
  for (const key of Object.keys(input)) {
    if (!allowed.includes(key)) throw new RangeError(`unknown option '${key}' for '${kind}'`);
  }
}
