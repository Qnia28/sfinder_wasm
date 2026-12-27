import { MAX_PATTERN_CASES, PatternExpansionError, parsePattern } from './pattern.mjs';

// Each bag owns its memo, so element indices and arbitrary fixed-string
// lengths need no reserved bits. All final draws share the same suffix.
function compileBag({ pieces, constraint, depth }, suffix) {
  const forbid = new Uint8Array(pieces.length);
  let excluded = 0;
  for (const rule of constraint ?? []) {
    const a = pieces.indexOf(rule[0]), b = pieces.indexOf(rule[2]);
    if (a < 0 || b < 0) continue;
    // A<B rejects A after B; A<A excludes A even on the first draw.
    if (a === b) excluded |= 1 << a;
    else forbid[a] |= 1 << b;
  }
  const memo = new Map();
  function state(offset, used) {
    if (offset === depth) return suffix;
    const key = offset * 128 + used;
    const cached = memo.get(key);
    if (cached) return cached;
    const edges = [];
    let weight = 0n;
    for (let bit = 0; bit < pieces.length; bit++) {
      const mask = 1 << bit;
      if (((used | excluded) & mask) || (used & forbid[bit])) continue;
      const child = state(offset + 1, used | mask);
      if (!child.weight) continue;
      edges.push({ piece: pieces[bit], child });
      weight += child.weight;
    }
    const node = { weight, edges };
    memo.set(key, node);
    return node;
  }
  return state(0, 0);
}

function compileBranch(branch) {
  let root = { weight: 1n, edges: [] };
  for (let i = branch.elements.length - 1; i >= 0; i--) {
    const element = branch.elements[i];
    if (element.kind === 'bag') {
      root = compileBag(element, root);
    } else {
      for (let j = element.depth - 1; j >= 0; j--) {
        root = { weight: root.weight, edges: [{ piece: element.value[j], child: root }] };
      }
    }
  }
  function* prefixes(take, start = root, prefix = '') {
    if (!start.weight) return;
    const stack = [{ node: start, queue: prefix, cursor: 0 }];
    while (stack.length) {
      const frame = stack[stack.length - 1];
      const { node, queue } = frame;
      if (queue.length === take) {
        stack.pop();
        yield {
          queue, weight: node.weight,
          completions: () => prefixes(branch.depth, node, queue),
          extend: () => node.edges.map(({ piece, child }) => ({ queue: queue + piece, weight: child.weight })),
        };
      } else if (frame.cursor === node.edges.length) {
        stack.pop();
      } else {
        const { piece, child } = node.edges[frame.cursor++];
        stack.push({ node: child, queue: queue + piece, cursor: 0 });
      }
    }
  }
  return { count: root.weight, prefixes };
}

export function validateMaxBatchPrefixes(maxBatchPrefixes) {
  if (!Number.isInteger(maxBatchPrefixes) || maxBatchPrefixes < 1 || maxBatchPrefixes > 1000000) {
    throw new RangeError('maxBatchPrefixes must be an integer in 1..1000000');
  }
}

export function bigIntToNumeric(value) {
  return value <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(value) : value.toString();
}

export function bigIntPercent(part, total) {
  return total ? Number(part * 100000000000000n / total) / 1000000000000 : 0;
}

export function createPatternPrefixSource(pattern, take) {
  if (!Number.isInteger(take) || take < 0) throw new RangeError('prefix length must be a nonnegative integer');
  const parsed = parsePattern(pattern);
  const branches = parsed.branches.map(compileBranch);
  return {
    depth: parsed.depth,
    total: branches.reduce((sum, branch) => sum + branch.count, 0n),
    *prefixes(prefixLength = take) {
      if (!Number.isInteger(prefixLength) || prefixLength < 0) throw new RangeError('prefix length must be a nonnegative integer');
      for (const branch of branches) yield* branch.prefixes(Math.min(prefixLength, parsed.depth));
    },
  };
}

// Queues cut to the pieces a PC can use. Repeating each prefix in proportion to
// its suffix count keeps rates and quality vectors comparable; one returned queue
// stands for `weight` queues of the full pattern.
export function expandWeightedPrefixes(pattern, take) {
  const weights = new Map();
  for (const { queue, weight } of createPatternPrefixSource(pattern, take).prefixes()) {
    weights.set(queue, (weights.get(queue) ?? 0n) + weight);
    if (weights.size > MAX_PATTERN_CASES) throw new PatternExpansionError(MAX_PATTERN_CASES);
  }
  let total = 0n, unit = 0n;
  for (const weight of weights.values()) {
    total += weight;
    for (let a = weight; a; [unit, a] = [a, unit % a]);
  }
  if (unit && total / unit > BigInt(MAX_PATTERN_CASES)) throw new PatternExpansionError(MAX_PATTERN_CASES);
  if (total > BigInt(Number.MAX_SAFE_INTEGER)) throw new PatternExpansionError(Number.MAX_SAFE_INTEGER);
  const queues = [];
  for (const [queue, weight] of weights) for (let n = weight / unit; n; n--) queues.push(queue);
  return { queues, weight: Number(unit) };
}
