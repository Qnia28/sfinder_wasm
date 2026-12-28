# Architecture

This document describes the current production architecture of `sfinder-wasm`.

## Layering

```text
Application / Worker Client
        |
        +-- PC worker (src/pc-worker-runtime.mjs)
        |      +-- input/pattern validation (pc-input.mjs, pattern.mjs)
        |      +-- shared enumeration & routing (pc-enumeration-engine.mjs, pc-routing-policy.mjs)
        |      |      +-- WASM wrapper (pc-wasm-backend.mjs -> wasm/pc_wasm.wasm)
        |      |      +-- 4-line legal-board table (wasm/legal_boards_4.lgb)
        |      +-- feature modules (path, chance, saves, minimals, per-save-minimals, pc-solve)
        |      +-- exact minimum-cover stack (cover-pipeline.mjs, cover-size-solver.mjs)
        |             +-- Rust/WASM exact solvers & 2↔2 refiner
        |             +-- lazy OR-Tools 9.15 CP-SAT (Rust size handoffs, disposable Worker)
        |             +-- lazy HiGHS 1.15.1 MIP (explicit or OR-Tools capability fallback)
        |
        +-- Batch worker (src/batch-worker-runtime.mjs)
               +-- batch features (cover, cover-percent, congruent, congruent-cover)
               +-- order-aware engine (wasm/batch_wasm.wasm)
```

## Rust search core (`rust/pc-core` & `rust/pc-wasm`)

`rust/pc-core` is organized into focused submodules with acyclic dependencies:

- **Board & legal placement:** `board.rs`, `piece.rs`, `legal.rs`, `hashing.rs`, `queue_codec.rs`, `reverse.rs`, and `movement.rs` (facade over `movement_exact.rs`, `movement_stride10.rs`, `movement_anchor.rs`).
- **Single-queue & DAG search:** `single_queue.rs` (concrete queue existence, enumeration, best, per-save), `dag.rs` (shared `FlatDag` with 2-step terminal leaf compression, `ExistDag`, reconstruction), `queue_trie.rs` (prefix-sharing Queue/Hold trie with DFS-preorder intervals), `order_language.rs`, `best_language.rs` (successful order suffixes per geometry for preferred solutions), and `geometry.rs`.
- **Pattern engine:** `pattern.rs` exposes the API, builds multiset roots and sets DAG limits. `pattern_dag.rs` groups states by board for breadth-first expansion, reuses placements and prunes impossible endings. `pattern_layer.rs` provides `Layer`, a reusable `LayerIndex` with 4-byte hash slots and a lazy `Stage7` cache. `pattern_compact.rs` compacts the graph. `pattern_probability.rs` handles existence and save outcomes; `pattern_enumerate.rs` streams results into CSR buffers.
- **Minimum cover:** `cover.rs` (facade) split into `cover_kernel.rs` (cover kernelization), `cover_refine.rs` (2↔2 quality refinement), `cover_bitmatrix.rs` (`FlatBitMatrix`, normalization, lower bounds, dominance mask), `cover_size.rs`, `cover_size_heuristics.rs`, `cover_integrated.rs`, `cover_threshold_model.rs`, and `cover_threshold.rs`.

`rust/pc-wasm` mirrors that separation: `lib.rs` (facade), `state.rs`, `runtime.rs` (including `solver_release_scratch`), `enumeration.rs`, `cover.rs` (including `solver_cover_size_bounded` and the flags-based `solver_cover_quality_at_size`), and `stats.rs`.

## JavaScript runtime & shared modules

- **WASM boundary:** `pc-wasm-backend.mjs` owns solver lifetimes; `pc-wasm-abi.mjs` provides queue packing, piece codes and scalar conversions. `pc-wasm-enumeration.mjs` handles enumeration, and `pc-wasm-cover.mjs` handles minimum cover, including direct calls with a packed coverage matrix.
- **Enumeration routing (`pc-enumeration-engine.mjs`, `pc-routing-policy.mjs`):** shares existence routing, cached scalar enumeration, and the pattern thresholds. Minimals and per-save minimals take compact pattern buffers directly for broad batches. PATH uses the geometry-only ABI, with scalar geometry for small batches.
- **Shared feature utilities:**
  - `save-swar.mjs`: 7×4-bit piece packing shared by `saves-feature.mjs`, `minimals-feature.mjs`, and `per-save-minimals-core.mjs`.
  - `cover-policy.mjs`: common options, budgets and diagnostics for both Minimals commands.
  - `cover-matrix.mjs`: compressed sparse row (CSR) cover views, transposition, witness quality checks, canonical ordering and temporary WASM buffers.
  - `pattern-prefix-source.mjs`: weighted prefix streaming and BigInt percent helpers for `count` modes.

## Execution profiles

### 4-line fast path
Uses `wasm/legal_boards_4.lgb` (compact legal-board lookup, stage-8 two-piece viability oracle, stage-9 exact finishing placements). Small batches stay on scalar search; broad batches switch to the shared multiset DAG (`64` cases for full enumeration / `path`, `2048` cases for existence-only `chance`).

### 5–6 line compatibility path
Uses the generic structural solver with `u128` stride-10 movement and `column_run_reject` pruning. Full enumeration switches to the shared multiset DAG at `8` cases (`4` for `path`). Existence uses the pattern backend from 256 unique queues and can select it earlier through a [bounded probe](ADAPTIVE_ROUTING_CACHE.md).

### Pattern DAG & CSR streaming
1. Concrete pattern expansion enforces a 1,000,000-case safety cap before materialization.
2. Each `Layer` groups remaining piece counts by board so states can share placements. For `path`, `minimals` and `per-save-minimals`, a layer skips pieces no input queue can play at that depth. Without Hold, only the piece at that position can be played; with Hold, any earlier piece or the next piece can also be played. This is a necessary condition, not a replacement for checking the whole order. Existence graphs remain independent of queue order. `LayerIndex` deduplicates the next layer by board and counts. Where available, stage-7 and stage-8 checks prune impossible three- and two-piece endings. After construction, `pattern_compact.rs` removes nodes that cannot reach a PC and compacts the node and edge arrays in place.
3. Terminal 1-piece steps use 2-step `FlatDag` leaf compression to cut reconstruction work.
4. During reconstruction for Minimals, prefixes that no input queue can play are skipped before restoring placement coordinates. The solver retains queue states for prefixes up to two pieces short of completion. With one piece left it caches just one prefix's states, replaying the step from its parent only when an uncached final move needs them. A completed order stores only its queue intervals. Multiple paths to the same geometry and piece order count once and keep the lowest [difficulty](API_REFERENCE.md#placement-quality), which is added up during the same walk. Each case then takes the best quality among the orders its queue can play.
5. Pattern enumeration streams directly into flat CSR buffers; JS copies the views and calls `solver_release_scratch` in `finally`. Cover wrappers use the same release boundary. Output vectors are temporary; legal tables, solver caches and resident fixed-K session inputs are separate.

### Chance after a graph limit

`chance` processes up to 1,000,000 prefixes per batch by default, including
long patterns in queues mode. Count mode honors `maxBatchPrefixes`.
`cover-percent` retains its own default of 65,536 in count mode.

When an existence graph exceeds its node or edge limit, `solver_first_boards`
returns the distinct post-clear boards for each possible first piece. JS tries
one board per piece in `IJLOSTZ` order, then the next board for each piece,
on one thread. A queue can play its first piece or, with Hold, its second.
After playing the second piece, putting the held piece at the front of the
remaining queue preserves all playable orders. Each child uses the existing
graph/scalar routing, and solved queues drop out of subsequent attempts.

If a graph fails with `r` placements left, further graph searches with at
least `r` placements left split immediately. The threshold, original error
and work budget belong to one request across batches, or one distinct
`cover-percent` board. Graph visits cost five units; scalar visits cost one.
After a graph failure the search stops at 6,000,000,000 units. Graph work is
charged after each graph attempt. Individual queues use `probeCanPc` with
the remaining budget, capped at `u32::MAX`. An exhausted queue search or
work budget rethrows the first `PatternSearchLimitError`.

## Asset loading

WASM modules, legal tables, HiGHS, and Worker loaders use retry-safe single-flight Promise caches: concurrent callers share initialization, successes are cached, and failures clear only their own attempt. Browser-reachable modules never statically import Node builtins.

Each PC solver caches placements by a single 64-bit key: the board occupies the low 60 bits and the piece occupies the next three. Within a WASM instance, 5–6-line solvers can share the legal tables already loaded by a 4-line or another tall solver. The first tall solver needs only the finishing oracles. A 4-line worker solver loads the full table. Closing a donor does not invalidate a recipient. In one Node process, the PC and Batch runtimes share the 4-line solver cached by `pc-solver-cache.mjs`, and a WASM trap in either clears that cache.

`worker-bridge.mjs` connects Node and browser workers. A threshold slot keeps its Rust solver in `quality-solver.worker.mjs` across requests. The same entry file handles one-shot Rust and CP-SAT jobs; the host terminates those workers when the job finishes. Both Rust and the CP-SAT quality model read the transferred offsets, candidate IDs and qualities directly.

The PC and Batch entry files share the [v2 request handler](API_REFERENCE.md#worker-protocol-v2). It sends optional progress messages followed by one result or structured error.

## Cover size and placement quality

1. **Size:** Rust removes forced and redundant structure. A solved kernel needs no further search. `sizeSolver: 'auto'` starts every residual kernel in Rust and hands large searches to CP-SAT (HiGHS if unavailable). Explicit `'rust'` keeps searching without a node limit or handoff.
2. **Quality:** at fixed K, optimize the sorted vector of best [placement quality](API_REFERENCE.md#placement-quality) values across cases. Bounded mode tries dominance pruning, integrated search and threshold search before local 2↔2 refinement. Hard kernels skip the bounded proof attempts. In optimal mode, a Rust probe can finish the proof; otherwise the automatic solver can hand off to CP-SAT. The [option and telemetry reference](API_REFERENCE.md#minimals) describes the budgets and how to identify the actual solver.
3. **Per-save minimals:** eligible single queues use `per_save_best`; broad patterns share compact enumeration across saves. The [quality scheduler](../src/quality-scheduler.mjs) serves both Minimals APIs. See [worker allocation](PER_SAVE_MINIMALS.md#quality-workers) for queue order, limits and recovery.

### Rust size proof

Branch and bound uses nonnegative row prices in units of 2⁻²⁴. Each column's
reduced cost is one minus the prices of the rows it covers. The price sum plus
all negative reduced costs bounds the remaining size from below. Reversing
a relaxed column choice raises this bound by the absolute reduced cost.
All proof comparisons use integers. Greedy and row-weighted local search
provide upper bounds; the returned selection is checked against every row.

The root prices all rows. Other nodes price up to 120 high-weight rows and
branch on a shortest remaining row. Siblings split their parent's share in
proportion to `exp(-2.5 × lower bound increase)`. The estimated node count
is visits divided by the completed share. Auto hands off above 10,000,000
estimated nodes before visit 1,000 and above 300,000 thereafter, or at 8,000
visits if unproved. For `E` residual entries the first check is after
`clamp(floor(3,000,000 / E), 1, 200)` visits and the root runs at most
`clamp(floor(30,000,000 / E), 1, 2,000)` iterations by default, with up to 1,000 local search steps.

With `minimals.sizeTimeLimitMs`, `solver_cover_size_best_effort` uses the same
handoff rules, up to `clamp(floor(10,000,000,000 / E), 100, 2,000)` root
iterations and 10,000 local search steps. It retains the largest root bound:
the number selected at the root plus the nonnegative, rounded-up dual bound.
Fixing preserves only smaller covers, so the bound is capped at the returned
size. A completed search sets the bound to that size. JS adds the solutions
forced by reduction to both counts. Equality proves K.

The clock starts just before reduction, after enumeration and matrix construction.
Rust can overrun the budget. JS gives CP-SAT the remaining time and keeps the
Rust cover on timeout, failure or lack of CP-SAT support. It skips synchronous
HiGHS. Proof status can depend on machine speed; longer limits can let CP-SAT
allocate more memory on large kernels. Quality runs outside the budget. Without
a size proof, only 2↔2 refinement is valid; fixed-K proofs require the minimum.

### Rust threshold proof

At fixed K, Rust maximizes the number of rows reaching each successive quality
level. If the current cover already reaches that level on every row, Rust skips
the search unless it still needs to break a final tie by ID. The automatic optimal solver does not
require that ID proof; `qualitySolver: 'rust'` and `'threshold'` retain it.
Within a search branch, Rust stops updating earlier levels once their proven
targets are met and restores their state on backtracking. This shortcut excludes
imported prefix counts, which must already be proven optimal for the same matrix and K.

### Minimum-cover quality reduction

For a proven minimum K with arbitrary quality ties, the [reduction](../src/cover-quality-reduction.mjs)
starts from the original weighted rows. A singleton forces its candidate. Each covered row
keeps its best forced quality as a constant and only retains improvements.
A candidate covering no outstanding row cannot occur in a minimum cover.
If another candidate can replace it at equal or higher quality on every
remaining row, at most one can be selected at minimum K. The reduction removes
the dominated candidate and replaces it in the hint if necessary.

Automatic optimal search shares one reduced matrix across the Rust probe,
Rust threshold search and CP-SAT. The probe budget and matrix telemetry
still use the original matrix. Rows with constant quality can be dropped:
adding the same multiset to every sorted quality vector preserves their order.
One forced ID represents the best fixed quality on each remaining covered
row, with a singleton requiring that ID. On return, the host restores the
other forced IDs and recomputes quality on every original row. Explicit Rust
engines retain stable IDs. Bounded search retains its original traversal
because its intermediate witnesses can affect the final refinement.

### Automatic quality scheduling

If the probe leaves quality unproved and CP-SAT is available, `quality-scheduler.mjs`
runs one engine at a time, stopping at the first validated exact proof:

1. Rust threshold search, up to 50,000 states.
2. CP-SAT, up to 5 deterministic time units **in total**. Each solve, including
   coverage reduction, gets at most the remaining budget.
3. Rust threshold search from scratch, up to 500,000 states.
4. CP-SAT from the last completed proof, without a handoff limit.

Both Rust runs and a fresh CP-SAT proof use the same seed: the probe cover
if it has K solutions, otherwise the size proof's cover. The scheduler waits
for worker termination before switching engines. An engine failure leaves
the other engine to finish without a handoff limit. Two failures reject the
request. Without CP-SAT, Rust runs alone. See [worker allocation](PER_SAVE_MINIMALS.md#quality-workers).

### CP-SAT quality proof

Explicit CP-SAT runs the same candidate reduction inside its worker.
To identify further fixed choices, a coverage-only CP model maximizes the
number of choices differing from the hint among still undecided candidates.
Each witness and its valid single swaps eliminate candidates from this check.
Only a proven maximum of zero differences fixes the remaining choices.
All calls in this optional check share 10 CP-SAT deterministic time units.
If this budget runs out, the quality proof proceeds without additional fixes.
If step 2 ends first, the host saves the undecided IDs and the unused part
of the 10 units. Step 4 rebuilds the model and continues testing those IDs;
it never treats them as fixed. After this check finishes, only its proven
fixed IDs are needed to replay the reduction from the original seed.
The quality proof counts fixed contributions at every level and checks each
witness against the worker's input rows. Stable-ID requests and fixed counts without
a minimum proof retain the full model.

At fixed K, the [quality model](../src/cpsat-quality-model.mjs) counts original rows
whose best selected solution reaches each quality level. It proves blocks of
levels in ascending order. The base width starts at three and decreases, down
to one, while `(rows + 1) ** width` exceeds `2^45`. Levels without variable
contributions are skipped. Each remaining radix is one plus the smaller of
the reachable variable row count and the last proven total from the preceding
block (initially all rows) minus this level's fixed count. The objective and
locks use only variable counts. The model keeps the base block, then adds
successive levels while the resulting radix product is at most `1e12`. After
checking the optimal objective and bound against the returned cover, it fixes
**each level's count** with a separate equality.

At a handoff the host keeps the number of completed blocks and their last
proven cover. That cover satisfies all earlier equalities, so step 4 can
recompute the exact counts and block boundaries without solving those
blocks again. An interrupted solve restarts; neither its incumbent nor its
native search state survives worker termination.

Step 2 uses `repairHint: false`: OR-Tools 9.15 can abort during hint repair
when a small remaining budget expires while loading its local model.
In step 4 and explicit CP-SAT, each quality block first tries `repairHint: false`;
retries vary hint repair and the random seed. The base search limit is
`D = min(150, max(60, 0.01 × (variables + constraints)))` in CP-SAT deterministic
time units, not wall seconds. Unproved blocks can retry: the first six attempts
use `D, D, D, 2D, 4D, 8D`; the seventh has no deterministic limit. A feasible
cover replaces the hint only if it strictly improves that block's integer
objective. Automatic and explicit CP-SAT optimal requests stop after quality is proved;
a lower-level caller can request a separate stable-ID tie proof.

## Batch engine (`rust/batch-wasm`)

The Rust engine separates row clears (`clear_map.rs`), mode rules (`mode.rs`), prepared queues (`queue_cache.rs`), cover search (`cover_dag.rs`) and congruent search (`congruent.rs`). The session state and public engine calls are in `ffi.rs`.

Batch cover preserves placement/order history separately from the PC solver:

- **2–6 lines (≤15 operations, ≤21-piece queues):** dedicated Rust/WASM search (`batch_wasm.wasm`) handles locked reachability (`Jstris 180` for cover, `TETRIO 180` for congruent), line-clear/mode tracking (with 64-bit clear masks above 10 operations), and queue/Hold coverage in one call.
- **Long queues (≤15 operations, >21 pieces):** Cover sends WASM the prefix needed by the largest accelerated target, plus one piece for Hold when enabled. It maps the result back to every original queue, including duplicates.
- **Target size:** a 2–6-line target has at most 60 cells (15 pieces), so every supported target uses `batch_wasm.wasm`.
- **Cover-percent:** delegates PC existence to the shared PC existence path, truncating >21-piece queues to the board's needed prefix with preserved weights.
