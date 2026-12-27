import { batchQueuePrefixes } from './batch-wasm-backend.mjs';
import { mirrorOperations, normalizeCoverMode } from './batch-orders.mjs';

// Cover-percent needs one hit per original case, before count applies suffix weights.
function coverDrawing(reachability, args, partitions) {
  const hits = new Uint8Array(args.cases.length);
  const coveredIndices = [];
  for (const operations of partitions) {
    const result = reachability.coverTarget({ ...args, operations });
    for (const index of result.coveredIndices) {
      if (hits[index]) continue;
      hits[index] = 1;
      coveredIndices.push(index);
    }
  }
  return { variants: [], coveredIndices };
}

function evaluateTarget(
  target,
  {
    cases,
    coveredFlags,
    reachability,
    useHold,
    mode,
    projectLongQueues,
    isMirror = false,
    coverageOnly = false
  }
) {
  const { _batchHeight, _partitions, ...publicTarget } = target;
  if (coverageOnly) {
    delete publicTarget.variants;
    delete publicTarget.orders;
  }
  const args = {
    base: target.base,
    operations: target.operations,
    cases,
    mode,
    useHold,
    coverageOnly,
    projectLongQueues
  };
  const { variants, coveredIndices: indices } = _partitions
    ? coverDrawing(reachability, args, _partitions) : reachability.coverTarget(args);
  const orders = [...new Set(variants.map(v => v.order))];
  // V8 serializes preallocated arrays as sparse even after every slot is filled.
  const covered = [];
  for (let i = 0; i < indices.length; i++) {
    const index = indices[i];
    coveredFlags[index] = 1;
    covered.push(cases[index]);
  }
  return {
    ...publicTarget,
    mirror: isMirror,
    mode,
    ...(coverageOnly ? {} : { variants, orders }),
    covered,
    coverage: indices.length,
  };
}

export function coverTargets(args) {
  const run = () => coverTargetsInSession(args);
  return args.reachability?.withSession ? args.reachability.withSession(run) : run();
}

function coverTargetsInSession({
  targets,
  queues,
  height = 4,
  reachability,
  reachabilityForHeight = null,
  useHold = true,
  mirror = false,
  mode = 'normal',
  coverageOnly = false
}) {
  mode = normalizeCoverMode(mode);
  const cases = queues.map(entry => typeof entry === 'string' ? entry : entry.queue),
    targetResults = [],
    coveredFlags = new Uint8Array(cases.length);
  const getReachability = targetHeight =>
    reachabilityForHeight ? reachabilityForHeight(targetHeight) : reachability;
  let queuePrefixes;
  const projectLongQueues = () => {
    if (!queuePrefixes) {
      let operationCount = 0;
      for (const target of targets) operationCount = Math.max(operationCount, target.operations.length);
      queuePrefixes = batchQueuePrefixes(cases, operationCount + (useHold ? 1 : 0));
    }
    return queuePrefixes;
  };
  for (const target of targets) {
    const targetHeight = target._batchHeight ?? height;
    const targetReachability = getReachability(targetHeight);
    if (!targetReachability) throw new Error(`missing batch reachability for height ${targetHeight}`);
    const options = {
      cases,
      coveredFlags,
      reachability: targetReachability,
      useHold,
      mode,
      projectLongQueues,
      coverageOnly
    };
    targetResults.push(evaluateTarget(target, options));
    if (mirror) {
      const mt = mirrorOperations(target.base, target.operations, targetHeight);
      targetResults.push(evaluateTarget(
        { ...target, base: mt.base, operations: mt.operations },
        { ...options, isMirror: true }
      ));
    }
  }
  const failed = [];
  for (let i = 0; i < cases.length; i++) {
    if (!coveredFlags[i]) failed.push(cases[i]);
  }
  return {
    mode,
    targets: targetResults,
    covered: cases.length - failed.length,
    total: cases.length,
    failed,
  };
}
