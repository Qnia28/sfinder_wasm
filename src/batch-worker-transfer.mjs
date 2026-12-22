const MIN_COVERED_ENTRIES = 4096;

export function encodeBatchResult(request, result) {
  if (request.compactCovered !== true || !result.targets?.[0]?.covered) return;
  let total = 0;
  for (const target of result.targets) total += target.covered.length;
  if (total < MIN_COVERED_ENTRIES) return;

  // Target views share one transferable buffer, including empty targets.
  const indices = new Uint32Array(total);
  const queueTable = [];
  const ids = new Map();
  let cursor = 0;
  const targets = result.targets.map(target => {
    const start = cursor;
    for (const queue of target.covered) {
      let id = ids.get(queue);
      if (id === undefined) {
        id = queueTable.length;
        ids.set(queue, id);
        queueTable.push(queue);
      }
      indices[cursor++] = id;
    }
    return { ...target, covered: indices.subarray(start, cursor) };
  });
  return {
    value: { compactCovered: true, queueTable, result: { ...result, targets } },
    transfer: [indices.buffer],
  };
}

export function decodeBatchResult(value) {
  if (value?.compactCovered !== true) return value;
  const { queueTable, result } = value;
  const targets = result.targets.map(target => {
    const indices = target.covered;
    const covered = [];
    for (let i = 0; i < indices.length; i++) covered.push(queueTable[indices[i]]);
    return { ...target, covered };
  });
  return { ...result, targets };
}
