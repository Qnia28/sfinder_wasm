# JavaScript API reference

This document defines the current public/runtime contract for `sfinder-wasm`.

## Recommended entry points

### PC Worker

```js
import {createPcWorkerClient} from '../src/pc-worker-client.mjs';
const client = createPcWorkerClient();
const result = await client.request(kind, input, {signal});
```

Both client factories accept an optional worker factory. For a raw Worker use `createPcWorker` or `createBatchWorker` from the corresponding client module.

Supported PC `kind` values:

```text
path
chance
saves
minimals
per-save-minimals
solve-one
solve-all
per-save-all
```

### Batch Worker

```js
import {createBatchWorkerClient} from '../src/batch-worker-client.mjs';
const batch = createBatchWorkerClient();
const result = await batch.request(kind, input, {signal});
```

Supported kinds:

```text
cover
cover-percent
congruent
congruent-cover
```

### Direct runtime dispatcher

```js
import {runPcWorkerRequest} from '../src/pc-worker-runtime.mjs';
const result = await runPcWorkerRequest({kind, input});
```

The dispatcher loads/reuses the correct WASM solver for the requested target
height. `getPcSolver(clear)` returns the cached PC solver. The Batch equivalent of the dispatcher is `runBatchWorkerRequest()` in `src/batch-worker-runtime.mjs`.

### Allowed Worker input keys

Pass an object as `input` (not `null`, an array or a primitive; otherwise `TypeError`).
Both dispatchers reject extra keys with `RangeError: unknown option 'key' for 'kind'`,
even when the value is `undefined`. The [4.0 migration messages](#rejected-331-names)
take precedence. Keep application metadata outside `input` and pass `signal` and
`onProgress` in the third argument to `client.request`.

| Worker | `kind` | Allowed keys in `input` |
|---|---|---|
| PC | `path` | `sourceFumen`, `pattern`, `clear`, `useHold` |
| PC | `chance` | `sourceFumen`, `pattern`, `clear`, `useHold`, `outputMode`, `maxBatchPrefixes` |
| PC | `saves` | `sourceFumen`, `pattern`, `clear`, `useHold`, `wantedSave` |
| PC | `minimals` | `sourceFumen`, `pattern`, `clear`, `useHold`, `wantedSave`, `sizeSolver`, `quality`, `qualitySolver`, `qualityTuning`, `telemetry` |
| PC | `per-save-minimals` | `sourceFumen`, `pattern`, `clear`, `useHold`, `title`, `sizeSolver`, `quality`, `qualitySolver`, `qualityTuning`, `telemetry`, `qualityWorkers` |
| PC | `solve-one` | `sourceFumen`, `pattern`, `clear`, `useHold`, `title` |
| PC | `solve-all` | `sourceFumen`, `pattern`, `clear`, `useHold`, `title` |
| PC | `per-save-all` | `sourceFumen`, `pattern`, `clear`, `useHold`, `title` |
| Batch | `cover` | `sourceFumen`, `pattern`, `clear`, `useHold`, `mode`, `mirror`, `outputMode`, `maxBatchPrefixes` |
| Batch | `cover-percent` | `sourceFumen`, `pattern`, `clear`, `useHold`, `mode`, `mirror`, `outputMode`, `maxBatchPrefixes`, `coverPattern`, `percentPattern` |
| Batch | `congruent` | `sourceFumen`, `pattern`, `clear`, `useHold`, `blueGarbage`, `maxSolutions` |
| Batch | `congruent-cover` | `sourceFumen`, `pattern`, `clear`, `useHold`, `mode`, `mirror`, `outputMode`, `maxBatchPrefixes`, `blueGarbage`, `maxSolutions` |

The key lists apply only to Worker requests, including direct dispatcher calls.
Both Worker and direct feature calls require booleans for `useHold` (default `true`),
`blueGarbage` and `mirror` (default `false`). Omission or `undefined` selects the
default; strings, numbers and `null` throw `RangeError`.

### Worker protocol v2

For either client, pass `onProgress` **in the request options**, alongside `signal`:

```js
const result = await client.request('minimals', input, {
  signal,
  onProgress({ phase, detail }) { updateStatus(phase, detail); },
});
```

Each route reports only the phases it uses:

| Worker | Progress phases |
|---|---|
| PC | `ready` (`detail.clear`), `enumerate`, `cover-size`, `quality-probe`, `quality-solve`, `encode` |
| Batch | `ready` (`detail.clear`), `solve`, `encode` |

These are stages, not percentages. Without a callback the worker sends no progress messages. A callback exception does not cancel the job; a non-function callback rejects the request with `TypeError`. Keep `input` structured-cloneable.

Raw Worker integrations send `{ id, kind, input, progress?: true }`. Match `id`
and keep listening until a terminal message:

| `type` | Other fields | Meaning |
|---|---|---|
| `progress` | `phase`, optional `detail` | Request is still active |
| `result` | `value` | Resolve with the original feature result |
| `error` | `error: { name, message, code?, details? }` | Reject; the client restores these fields on an `Error` |

PC and Batch use the same envelopes; neither sends a stack trace. Deploy clients
and workers together. Aborting an active request terminates its worker. Aborting
a queued request leaves the active one running.

### Low-level PC WASM changes

| Operation | PC WASM exports |
|---|---|
| Reduce the coverage matrix | `solver_cover_kernelize`; `solver_cover_kernel_case_count`, `solver_cover_kernel_entry_count`, `solver_cover_kernel_solution_count`, `solver_cover_kernel_forced_count`; `solver_cover_kernel_offsets_ptr`, `solver_cover_kernel_ids_ptr`, `solver_cover_kernel_solution_ids_ptr`, `solver_cover_kernel_forced_ptr` |
| Prove cover size or size and quality together | `solver_cover_size`, `solver_cover_size_bounded`, `solver_cover_optimal` |
| Optimize at proven size or refine a witness | `solver_cover_quality_at_size`, `solver_cover_refine_2x2` |
| Read results | `solver_cover_selected`, `solver_cover_quality_len`, `solver_cover_quality`, `solver_cover_searched_states` |
| Read completed threshold levels (research WASM only) | `solver_cover_proven_prefix_len`, `solver_cover_proven_prefix` |

`solver_cover_size_bounded(ptr, offsets, caseCount, ids, entryCount, solutionCount,
stateBudget)` visits at most `stateBudget` states (`0` means unlimited). Read the
return value as unsigned: the proven minimum K, `0xfffffffe` if the proof needs
more states, or `0xffffffff` on error. On budget exhaustion the solver clears
the selection and records the visit count in `solver_cover_searched_states`.
`solver_cover_size` keeps its six arguments and has no state limit. Both use
the same memo table limit described under [minimals](#minimals).

Use `solver_cover_quality_at_size(ptr, offsets, caseCount, ids, qualities,
entryCount, solutionCount, coverSize, seed, seedCount, locked, lockedCount,
stateBudget, flags)` with the proven minimum size of the **same** matrix; completion certifies quality at that size. All arguments and
the return value are WASM `i32`; interpret return values as unsigned. A budget
of zero is unlimited. `0xffffffff` means error and `0xfffffffe` means the
budget was exhausted. The product accepts flags `0` (stable threshold), `1`
(integrated), `3` (integrated with dominance) or `4` (threshold, any optimal
tie). A nonempty locked prefix requires flags and budget both zero. Flags `8`
(record completed threshold levels) and `17` (partitioned integrated search)
are research-only; neither is accepted by the distributed PC WASM.
Other combinations are rejected. In the JS wrapper, `anyTie: false` (default)
requests the canonical ID tie-break; `anyTie: true` allows any optimal tie
in threshold search and is incompatible with a locked prefix.

Copy enumeration, kernel, fixed-K and refinement results **before** releasing
scratch with `solver_release_scratch(ptr)`. The JS wrappers do this automatically. The solver's legal tables,
placement and probability caches, statistics, and external session input
allocations survive release. Batch WASM has no ABI change.

## Common PC inputs

```js
{
  sourceFumen: 'v115@...',
  pattern: '*p7',
  clear: 4,
  useHold: true,
}
```

- `sourceFumen`: PC commands read the first page, including its active piece if locked (`lock` is not `false`).
- `pattern`: SFinder queue pattern, except exact single-queue commands. In PC and Batch patterns, `;`, LF, CR and CRLF separate branches. Empty branches are ignored. Nonempty branches must have equal queue length (`PatternSyntaxError`). `normalizedPattern` uses `;` for line breaks; the original input is preserved in `pattern`. Direct pattern expansion has a default 1,000,000-concrete-case safety cap; low-level callers may pass an explicit `maxCases` to the pattern API.
- `clear`: integer target height from 2 through 6.
- `useHold`: whether Hold is available.

`solve-one`, `solve-all`, `per-save-all` and `per-save-minimals` also return the
selected height as `clear`.

PC commands use **Jstris 180** rotations and kicks, matching `sfinder-man`.
Standalone SFinder defaults to SRS with 90° turns only. Large patterns can
also reach a [search graph limit](#input-errors) independently of the expansion cap.

PC commands reject Fumens with occupied cells above the target height. In the
low-level PC solver's raw bitboard representation, only the lowest `10 * height`
bits represent cells; higher bits are ignored by the search.

For `path`, `chance` (both modes), `saves` and `minimals`, count empty cells
in the bottom `clear` rows before deleting complete rows. The count must be a
positive multiple of four, and each branch must supply at least `empty / 4`
pieces. Violations throw `RangeError` before expansion. A valid search with
no solutions still yields zero solutions or 0% (`minimals` throws as below).

## path

Input: common PC inputs.

`path` enumerates every distinct PC solution geometry that is reachable by at
least one concrete pattern case. Internally it chooses a scalar cached path or
the packed pattern WASM backend; this dispatch is not part of the public result
semantics.

`path` counts identical cell layouts by piece type once. SFinder can count
different placement histories for the same layout separately, so `solutionCount`
may differ slightly.

The output Fumen contains one page per distinct solution. Pages are sorted by
coverage descending; equal-coverage solutions use canonical ASCII key order (`compareStableKeys`, locale-independent) as a
deterministic tie-break. Each page comment is:

```text
32.86% (1656/5040)
```

where the denominator is the total number of concrete pattern cases. Duplicate
semicolon branches remain distinct cases and therefore contribute separately to
both the numerator and denominator. This also applies to `chance`: counts add
across `;` branches. SFinder `percent` truncates queues to the required length
and removes duplicates, so both the denominator and percentage can differ.

Result:

```js
{
  normalizedPattern,
  pattern,
  total,
  solutionCount,
  coverageCounts,
  enumerationBackend,       // "scalar" or "pattern"; diagnostic only
  fumen,         // null when no solution exists
}
```

## chance

Input: common PC inputs.

Result:

```js
{
  total,
  success,
  failed,
  failedQueues,
  percent,
}
```

With `outputMode: 'count'`, `chance` omits `failedQueues`. Each of `total`, `success` and `failed` is a number up to `2^53 - 1` and a decimal string above it. For consistent string types, use `totalExact`, `successExact` and `failedExact`. `maxBatchPrefixes` limits the number of distinct queue prefixes processed per batch (default `65536`, integer `1..1000000`; invalid values throw `RangeError`).

## saves

Additional input:

```js
wantedSave: 'T&&I'
```

or an array / comma-separated list of expressions.

When every queue has exactly one more piece than the required placements, Saves
uses compact per-queue masks and last-bag-aware outcome dictionaries automatically.
Longer queues retain multiplicities when evaluating save expressions.

Single-expression result preserves the historical flat shape:

```js
{
  normalizedPattern,
  pattern,
  total,
  saveExpression,
  saveAlias,
  saveLabel,
  success,
  failed,
  failedQueues,
  percent,
}
```

Multiple expressions return:

```js
{
  normalizedPattern,
  pattern,
  total,
  wantedSaveResults: [ /* same per-expression statistics */ ],
}
```

Empty/omitted/`ALL` returns `saveResults` containing all exact save strings.
See [Save expressions](SAVE_EXPRESSIONS.md).

## minimals

`minimals` covers every successful case using the minimum number of solutions (`minimalCount`, K). `wantedSave` optionally filters solutions; omission, an empty string or `ALL` disables filtering. At fixed K, placement quality compares the sorted vector of best `playableOrderCount` values across covered cases. Different covers can tie at the same optimum.

| Input | Values and behavior |
|---|---|
| `sizeSolver` | `'auto'` (default), `'rust'`, `'highs'`, `'cpsat'`. Auto sends wide kernels (residual cases ≥ 200, candidates ≥ 112 and entries ≥ 2200) directly to OR-Tools CP-SAT. For compact kernels it starts in Rust. If 2,000,000 visited states do not suffice, CP-SAT proves K from the same kernel. In both cases auto uses HiGHS when CP-SAT is unavailable; explicit `'cpsat'` reports an error. See [runtime requirements](../ORTOOLS_INTEGRATION_AND_LICENSE.md). |
| `quality` | `'bounded'` (default): attempt a quality proof within state budgets, then refine if needed. Hard kernels skip the quality proof and go straight to 2↔2 improvement (`refined-hard-kernel`). `'optimal'`: prove optimal placement quality. `'refine'`: use local 2↔2 improvement without running the bounded proof stages. |
| `qualitySolver` | `'auto'` (default) can hand off from Rust to CP-SAT; `'rust'` uses a Rust probe and threshold proof; `'integrated'` and `'threshold'` select those Rust proof engines directly; `'cpsat'` selects CP-SAT directly. Explicit choices require `quality: 'optimal'` (`RangeError`) and are intended for diagnostics and comparisons. Without automatic handoff they can be hundreds of times slower than `'auto'`. |
| `telemetry` | `false` (default), `'timing'` or `'trace'`. Trace adds detailed bounded-search matrix and witness data. `true` is invalid. |

Explicit `sizeSolver: 'rust'` runs without a state limit or handoff. Rust stops saving new states when the estimated memory for the size search's memo table, including keys and overlapping tables during growth, would exceed 512 MiB. Search remains exact but may take much longer. This limit applies to the table, not total memory. Proving K for `minimals` or `per-save-minimals` can take several minutes or more on 5–6-line boards with many solutions.

The same quality default applies to `solveMinimumCoverAsync`, `solveStagedCoverAsync` and `calculatePerSaveMinimalsFromBoardAsync`. Even when K is proved quickly, `quality: 'optimal'` has no built-in deadline and can take more than 15 minutes with hundreds of unforced candidates and dozens of unfilled slots. Use `'bounded'` or `'refine'` to limit time spent on quality. Pass an `AbortSignal` as `signal` to the worker client for cancellation.

After the initial probe, an automatic optimal proof with CP-SAT available uses the first matching handoff tier. Here `u` and `d` are unforced candidates and unforced slots in the original matrix. A hard kernel meets the wide-kernel thresholds above or has at least 650 residual cases, 105 candidates and 6000 entries.

| Handoff tier | Condition | Rust threshold states before CP-SAT |
|---|---|---:|
| `direct-cpsat` | u ≥ 650 and d ≥ 20 | 0 |
| `short-rust` | u ≥ 350 and d ≥ 28 | 15 billion / entries, clamped to 400,000–1,500,000 |
| `medium-rust` | Hard kernel, or (u ≥ 350 and d ≥ 19), or d ≥ 28 | 110 billion / entries, clamped to 400,000–3,500,000 |
| `long-rust` | Otherwise, or missing matrix counts | 10,000,000 |

Round quotients down; zero entries select the upper limit. A completed Rust proof needs no handoff.

The worker returns `pattern` (input), `normalizedPattern` (finder syntax), `total`, `success` (cases covered after filtering), `minimalCount`, `coverageCounts`, `fumen`, `qualityProven` and `diagnostics`. `qualityProven` describes the quality proof only; a false value never makes K approximate. Lower-level JS calculations also expose the `qualityVector`.

If no case qualifies, `minimals` throws `Error` with one of two messages:

- `no minimal: no PC solutions found for the given board and pattern`
- `no minimal: no PC solutions matched wantedSave (...)` when the filter excludes every solution.

### Expert tuning: `qualityTuning`

Pass a partial plain object. Unknown fields, non-integers and out-of-range values throw `RangeError` even when the current mode does not use that field. All ranges below are inclusive. A state budget of zero skips that attempt.

| Mode | Field | Default | Integer range | Meaning |
|---|---|---:|---|---|
| bounded | `candidateCutoff` | 192 | 0..0x7fffffff | Select the low budget at or above this many unforced candidates. |
| bounded | `slotCutoff` | 16 | 0..0x7fffffff | Select the low budget at or above this many unforced slots. |
| bounded | `highBudget` | 100000 | 0..0xfffffffd | Integrated states below both cutoffs. |
| bounded | `lowBudget` | 10000 | 0..0xfffffffd | Integrated states when either cutoff is met. |
| bounded | `integratedBudget` | adaptive | 0..0xfffffffd | Override the integrated state budget. |
| bounded | `dominanceBudget` | 2500 | 0..0xfffffffd | Integrated search with candidate dominance. |
| bounded | `thresholdBudget` | 5000 | 0..0xfffffffd | Sequential threshold search. |
| optimal (auto/rust) | `probeBudget` | adaptive | 0..0xfffffffd | Override the initial probe budget. |
| optimal (auto/rust) | `probeFullBudget` | 100000 | 0..0xfffffffd | Probe at or below the slot cutoff. |
| optimal (auto/rust) | `probeSeedBudget` | 1000 | 0..0xfffffffd | Seek an initial witness above the slot cutoff. |
| optimal (auto/rust) | `probeSlotCutoff` | 14 | −1..0x7fffffff | Maximum unforced slots for a full probe. |
| optimal (auto/rust) | `probeHardSlotCutoff` | 9 | −1..0x7fffffff | Same cutoff for a hard kernel. |

With an explicit integrated budget B, omitted dominance and threshold budgets default to floor(B/20) and floor(B/10), respectively, each clamped to at least one and at most its default cap. B = 0 sets both defaults to zero. A probe cutoff of −1 disables the full probe for known depths. Unforced slots are K minus the number of distinct candidates forced by singleton rows.

### Diagnostics

`diagnostics.size` identifies the requested and actual size solver. `diagnostics.quality` describes the quality result, including bounded fallback and per-stage budgets/state counts (null outside bounded mode). `diagnostics.telemetry` is null unless requested. An explicit `qualitySolver: 'integrated'` proof reports `quality.solver: 'rust-integrated'` and `quality.outcome: 'integrated-proven'`. Its optimal telemetry has `winner: null` and `probe.used: false`: this proof ran directly, without a preliminary probe.

```ts
type CoverDiagnostics = {
  size: {
    requested: 'auto' | 'rust' | 'highs' | 'cpsat';
    resolved: 'rust' | 'highs' | 'cpsat' | 'kernel' | 'direct' | null;
    kernel: {
      cases: number;
      solutions: number;
      entries: number;
    } | null;
  };
  quality: {
    mode: 'bounded' | 'optimal' | 'refine';
    solver:
      | 'direct'
      | 'trivial'
      | 'rust-combined'
      | 'rust-dominance'
      | 'rust-integrated'
      | 'rust-threshold'
      | 'cpsat'
      | 'refine-2x2'
      | 'none'
      | null;
    outcome:
      | 'direct'
      | 'trivial'
      | 'small-exact'
      | 'dominance-proven'
      | 'integrated-proven'
      | 'threshold-proven'
      | 'cpsat-proven'
      | 'refined-explicit'
      | 'refined-hard-kernel'
      | 'refined-budget-exceeded'
      | 'size-only'
      | 'empty'
      | null;
    fellBack: boolean;
    budgets: {
      dominance: number | null;
      integrated: number | null;
      threshold: number | null;
    } | null;
    states: {
      dominance: number | null;
      integrated: number | null;
      threshold: number | null;
    } | null;
  };
  telemetry: BoundedTelemetry | OptimalTelemetry | null;
};

type BoundedTelemetry = {
  schema: 1;
  qualityMode: 'bounded' | 'refine';
  telemetryMode: 'timing' | 'trace';
  hardKernel: boolean | null;
  appliedBudgets: {
    dominance: number;
    integrated: number;
    threshold: number;
  };
  budgetSelection?: {
    budget: number;
    reason:
      | 'explicit-budget'
      | 'size-upper-bound'
      | 'forced-cover-bound'
      | 'singleton-lower-bound'
      | 'singleton-complete';
    candidates: number;
    coverSize: number;
    visitedRows: number;
    forcedLowerBound: number;
    forcedUpperBound: number;
    featuresComplete: boolean;
    forcedCandidates: number | null;
    unforcedCandidates: number | null;
    unforcedSlots: number | null;
  };
  matrix?: {
    candidates: number;
    coverSize: number;
    forcedCandidates: number;
    unforcedCandidates: number;
    unforcedSlots: number;
  };
  stages: Array<{
    name:
      | 'small'
      | 'prepare'
      | 'cover-size'
      | 'features'
      | 'dominance'
      | 'integrated'
      | 'threshold'
      | 'refine';
    ms: number;
    budget: number | null;
    completed: boolean | null;
    states: number | null;
    passes?: number | null;
    inputKeys?: string[] | null;
    keys?: string[] | null;
    qualityVector?: number[] | null;
  }>;
  reason: string;
  totalMs: number;
};

type OptimalTelemetry = {
  schema: 2;
  qualityMode: 'optimal';
  telemetryMode: 'timing' | 'trace';
  probeTuning: {
    probeSlotCutoff: number;
    probeHardSlotCutoff: number;
    probeFullBudget: number;
    probeSeedBudget: number;
  };
  hardKernel: boolean | null;
  matrix: {
    candidates: number;
    coverSize: number;
    forcedCandidates: number | null;
    unforcedCandidates: number | null;
    unforcedSlots: number | null;
    rows: number;
    entries: number | null;
  } | null;
  probe: {
    used: boolean;
    budget: number | null;
    completed: boolean;
    states: number | null;
    ms: number | null;
  };
  threshold: {
    started: boolean;
    seedSource: 'size' | 'probe' | null;
    states: number | null;
    ms: number | null;
    completed: boolean;
    stateBudget: number | null;
    budgetExhausted: boolean;
    stallRescued: boolean;
  };
  cpsat: {
    handoffTier: 'direct-cpsat' | 'short-rust' | 'medium-rust' | 'long-rust' | null;
    started: boolean;
    seedSource: 'size' | 'probe' | null;
    outcome: string | null;
    ms: number | null;
    retries: number | null;
    retriedStages: number | null;
    maxStageDeterministicTime: number | null;
  };
  winner: 'small' | 'empty' | 'trivial' | 'probe' | 'threshold' | 'cpsat' | null;
  totalMs: number;
};
```

`budgetSelection` can describe a partial scan. Bounded `matrix` and stage witness arrays are trace-only; `passes` belongs to the refinement stage. Unmeasured optimal engine counters are null. The CP-SAT handoff tier describes how much Rust search is allowed before handoff; `threshold.stallRescued` records Rust recovery during a stalled proof.

## per-save-minimals

Use the same solver, tuning and telemetry options as `minimals`. Every expanded queue must have `piecesNeeded + 1` pieces. `qualityWorkers` accepts `'auto'` (half the reported cores rounded down, clamped to 1–4), `0` (one save at a time, automatic budget within it), or an integer 1–4 (additional shared cap). See [per-save worker allocation](PER_SAVE_MINIMALS.md#quality-workers).

Result:

```js
{
  clear,
  occupiedCells,
  remainingCells,
  piecesNeeded,
  expectedQueueLength,
  total,
  pcSuccess,
  pcRate,
  results: {
    T: {
      piece,
      success,
      pcSuccess,
      total,
      saveRate,
      guaranteed,
      minimalCount,
      coverageCounts,
      playableOrderCount,
      label,
      qualityProven,
      diagnostics, // same CoverDiagnostics shape as minimals
    },
    // ...
  },
  pageCounts,
  fumen,
}
```

`pcRate` is a fraction of all cases; `saveRate` is a fraction of PC successes
and is null if there are none. A save is `guaranteed` only if at least one case
succeeds and every successful case can save that piece.
When no PC succeeds, `fumen` still contains the introduction page alone;
it is not `null`.

## solve-one

Requires one exact queue of exactly `piecesNeeded` pieces.

Result includes geometry counts and either one preferred Fumen or `fumen: null`
when unsolved. The preferred solution maximizes `playableOrderCount`, then uses
the stable solution key. A returned solution always has a positive integer
`playableOrderCount`; missing, zero, or malformed quality metadata is treated as
an internal/backend error rather than silently converted to zero.

## solve-all

Requires one exact queue of exactly `piecesNeeded` pieces. Returns
`solutionCount` and a combined Fumen containing every distinct solution.

## per-save-all

Requires one exact queue of exactly `piecesNeeded + 1` pieces. Returns every
solution grouped by saved piece with `pageCounts`.

## Batch inputs

Batch operations require integer `clear` values from 2 through 6; fractional, string, NaN, and out-of-range heights are rejected before dispatch.

Batch results use `BigInt` bitmasks for `base`, `operations[].mask`, each entry
in `masks`, and `trace[].mask` where present. Bit `y * 10 + x` represents cell
`(x, y)` from the bottom left. Worker `postMessage` preserves these values.
For JSON, convert them explicitly, for example:

```js
JSON.stringify(result, (_, value) => typeof value === 'bigint' ? value.toString() : value)
```

### cover

```js
{
  sourceFumen,
  pattern,
  clear: 4,
  mode: 'normal',
  mirror: false,
  useHold: true,
}
```

Returns `pattern`, `normalizedPattern`, `covered`, `total`, `failed`, `percent` and `targets`. Queue-list modes include `failedQueues`.

`mode` accepts `normal`, `b2b`, `any`/`tsm`, `tss`, `tsd`, `tst`, `tetris`,
`tetris-end`, `1l`..`4l`, and `1l-or-pc`..`4l-or-pc`. T-spin modes use exact
Jstris-180 locked reachability. `tsm` accepts a line-clearing Mini or Regular
T-spin; `tss`/`tsd`/`tst` require a Regular T-spin clearing at least 1/2/3 lines.

On one page, all colored cells are target pieces, as in `ezcover`. Use gray
(`X`) for the existing stack or provide a continuous placement history.
Multi-page Fumens have two behaviors. Unrelated pages are separate cover targets.
A continuous locked-operation history (including solution-finder `spin --split
yes` output) is detected and unfolded into one target so line-clear history is
preserved. A 4-line history may temporarily use an internal 5- or 6-row
reachability domain; this does not change the requested `clear` value. The
internal height is chosen from all occupied page-field cells and operations so
upper blockers that affect a later spin/tuck are not truncated.

### cover-percent

Accepts `coverPattern` and `percentPattern`; `pattern` can act as the common
fallback. It treats each Fumen page as a separate
colored drawing, including that page's operation. Identical reassembled
drawings appear once. Solve uses the bottom `clear` rows of each drawing as
gray cells, not the last field of a continuous history. Empty cells must be
divisible by four, and the percent queue must contain enough pieces to fill
them. A filled drawing (zero empty cells) is allowed in both modes.
A short **cover** queue can instead give 0% coverage. Both output modes
rank by Solve and return the colored drawings. `mirror: true` includes the
mirrored targets. When several decompositions or a symmetric mirror produce
the same drawing, its `covered` and `coverPercent` come from the last matching
target, as in `ezcoverpercent`. Overall `covered` and `totalCoverPercent` use
the union across all targets.
`coverPattern` and `percentPattern` echo the selected inputs; `normalizedCoverPattern` is the finder form. `solutions` contains `solutionCount` ranked drawings.
Repeated input queues keep their WASM pattern weights in both output modes.

### congruent

```js
{
  sourceFumen,
  pattern,
  clear: 4,
  blueGarbage: false,
  useHold: true,
}
```

Returns `pattern`, `normalizedPattern`, `solutionCount`, `solutions` and `fumen`.
The following rules also apply to all `congruent-cover` modes (`variants`,
`coverage`, `count`):

- Every page must fit within `clear`. Count the colored cells on each page as
  `fill`, including gray cells only when `blueGarbage: true`.
- Search a page if `fill` is divisible by four and the original pattern has at
  least `fill / 4` pieces. Zero fill is valid. Search qualifying pages independently
  in input order; identical solutions on different pages count separately.
- If no page qualifies, the request throws `RangeError` before pattern expansion.
  Among pages with a fill count divisible by four, the error reports the first
  page needing the fewest pieces (`Should specify equal to or more than P pieces: CurrentPieces=D`).
  If there are no such pages, it reports the first page's fill count
  (`Fill block in field should be multiples of 4: FillCount=F`).
  Multi-page inputs prefix either message with `Fumen page N: ` (one-based).
- If the search runs but finds no solutions, it throws `Error: no congruent solutions`.

### congruent-cover

Combines congruent generation with cover analysis. Supports `mode`, `mirror`,
`blueGarbage`, and `useHold`. Results include `solutionCount` and `targets`.

See [Batch engine](BATCH_ENGINE.md) for target Fumen/color/physics semantics.

## Input errors

The runtime intentionally rejects malformed or unsupported input rather than
silently coercing it. Examples include:

- target height outside 2–6;
- occupied cells above the selected target height;
- malformed queue patterns;
- exact queue length mismatch;
- save analysis branches without final-bag metadata;
- `path`, `chance`, `saves`, `minimals`: the empty cell count must be a positive
  multiple of four and the pattern must supply at least `empty / 4` pieces (`RangeError`);
- `per-save-minimals`: the same empty cell rule applies, but each queue must have
  exactly `empty / 4 + 1` pieces, including the save (`PerSaveMinimalsInputError`);
- `congruent` and `congruent-cover`: no page meets the [fill count and pattern length requirements](#congruent) (`RangeError`).

`chance`, `saves`, `path`, `minimals` and `per-save-minimals` can build a
directed acyclic graph (DAG) of shared search states. Each graph may contain
up to 36,000,000 nodes and 120,000,000 edges. Exceeding either limit stops
the request with `PatternSearchLimitError` (`code: 'PATTERN_DAG_LIMIT'`,
`details: { maxNodes, maxEdges }`). Shorten the pattern or fill more cells
on the board. Count mode can still reach this limit. The PC Worker discards
its shared WASM instance after a `WebAssembly.RuntimeError` and creates a
fresh one for the next request.

## Batch output modes and limits

- **`cover` and `congruent-cover` `outputMode`:** `'variants'` (default), `'coverage'` (omits detailed Fumen/solutions/orders/variants while keeping `failedQueues`), or `'count'` (omits queue lists and returns exact weighted decimal strings `totalExact`, `coveredExact`, `failedExact`).
- **`cover-percent` `outputMode`:** `'queues'` (default) or `'count'` (adds exact decimal count strings while retaining Fumen). Both modes support valid queues longer than 21 pieces by evaluating the needed per-board prefix with preserved weights.
- **Count types:** `total`, `covered`, `failed`, `targets[].coverage` and the per-drawing counts `covered`, `solve`, `solveTotal` each switch from number to decimal string above `2^53 - 1`. Use the corresponding `*Exact` fields (such as `coverageExact`) for strings at every size.
- **`maxBatchPrefixes` in `'count'` mode:** `cover`, `cover-percent` and `congruent-cover` process at most this many distinct queue prefixes per batch (default `65536`, integer `1..1000000`; otherwise `RangeError`).
- **`congruent` / `congruent-cover` `maxSolutions` (default `20000`):** caps the total number of emitted solution rows across all pages in the request (each page deduplicates its own queue-validated solutions; identical rows emitted from separate pages still count toward the global limit). Reaching `maxSolutions` exactly succeeds (even if trailing pages have 0 solutions); any solution beyond `maxSolutions` throws `CongruentLimitError` without partial output.

## Rejected 3.3.1 names

The PC dispatcher rejects a listed option with a defined value, even on a request that would not otherwise use it. It throws `RangeError` with the replacement or removal notice. Do not send both names.

| Rejected PC input | Use instead |
|---|---|
| `targetLines` | `clear` |
| `primary`, `Primary`, `useHiGHS`, `UseHiGHS` | `sizeSolver`; the CP-SAT value is `'cpsat'`, not `'ortools'` |
| `secondary`, `exactHumanQuality` | `quality` and, for optimal proofs, `qualitySolver` |
| `filterWorkers`, `secondaryWorkers` | `qualityWorkers` |
| `fastPolicy`, `secondaryTriage` | Partial `qualityTuning` object |
| `fastStateBudget`, `fastPreviewBudget`, `fastGraceBudget`, `secondaryProbeBudget` | `qualityTuning.integratedBudget`, `.dominanceBudget`, `.thresholdBudget`, `.probeBudget` respectively |
| `fastDiagnostics`, `secondaryDiagnostics` | `telemetry` |
| `singleSaveMask`, `outcomeCache`, `primaryProof`, `secondaryCpDelayMs`, `candidateLimit` | Remove the option. Compact masks are automatic; single-queue search is exact. |

PC also rejects `legacy-minimals` (use `minimals`), `fourth` and `fifth`. Batch rejects `coverpercent` and `congruentcover` with `RangeError`; use `cover-percent` and `congruent-cover`. Batch cover operations reject non-boolean `mirror` with `RangeError`, including `'yes'` and `'no'`; use `true` or `false` (default).

To replace `fourth`, use `path` for all placements or `per-save-minimals` for
minimum sets by unused piece when the queue length is `piecesNeeded + 1`.
For cumulative save rates, use `saves` with successive OR expressions and
a pattern such as `J,T,O,[^TO]p4` (J held, T and O next).
