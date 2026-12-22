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
        |             +-- lazy OR-Tools 9.15 CP-SAT (wide kernels & Rust 2M-state handoffs, disposable Worker)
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
- **Minimum cover:** `cover.rs` (facade) split into `cover_kernel.rs` (cover kernelization), `cover_refine.rs` (2↔2 quality refinement), `cover_bitmatrix.rs` (`FlatBitMatrix`, normalization, lower bounds, dominance mask), `cover_size.rs`, `cover_integrated.rs`, `cover_threshold_model.rs`, and `cover_threshold.rs`.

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
2. Each `Layer` groups remaining piece counts by board so states can share placements. `LayerIndex` deduplicates the next layer by board and counts. Where available, stage-7 and stage-8 checks prune impossible three- and two-piece endings. After construction, `pattern_compact.rs` removes nodes that cannot reach a PC and compacts the node and edge arrays in place.
3. Terminal 1-piece steps use 2-step `FlatDag` leaf compression to cut reconstruction work.
4. Playable orders are projected across concrete queues with a prefix-sharing Queue/Hold trie.
5. Pattern enumeration streams directly into flat CSR buffers; JS copies the views and calls `solver_release_scratch` in `finally`. Cover wrappers use the same release boundary. Output vectors are temporary; legal tables, solver caches and resident fixed-K session inputs are separate.

## Asset loading

WASM modules, legal tables, HiGHS, and Worker loaders use retry-safe single-flight Promise caches: concurrent callers share initialization, successes are cached, and failures clear only their own attempt. Browser-reachable modules never statically import Node builtins.

Each PC solver caches placements by a single 64-bit key: the board occupies the low 60 bits and the piece occupies the next three. Within a WASM instance, 5–6-line solvers can share the legal tables already loaded by a 4-line or another tall solver. The first tall solver needs only the finishing oracles. A 4-line worker solver loads the full table. Closing a donor does not invalidate a recipient.

`worker-bridge.mjs` connects Node and browser workers. A threshold slot keeps its Rust solver in `quality-solver.worker.mjs` across requests. The same entry file handles one-shot Rust and CP-SAT jobs; the host terminates those workers when the job finishes. Rust reads the transferred offsets, candidate IDs and qualities directly.

The PC and Batch entry files share the [v2 request handler](API_REFERENCE.md#worker-protocol-v2). It sends optional progress messages followed by one result or structured error. Internal CP workers separately report model-ready, stage-start, attempt-return and stage-complete heartbeats. Accepted heartbeats restart the scheduler's silence timer without changing the native CP solve options, deterministic limits or witness.

## Cover size and placement quality

1. **Size:** Rust removes forced and redundant structure. A solved kernel needs no further search. `sizeSolver: 'auto'` sends residual kernels with at least 200 cases, 112 solutions and 2,200 entries directly to CP-SAT. Other kernels start in Rust. If Rust cannot prove the minimum size K within 2,000,000 states, CP-SAT takes over the same kernel. Both routes use HiGHS when the runtime lacks CP-SAT support. Explicit `'rust'` keeps searching without a state limit and stops growing its memo table at about 512 MiB.
2. **Quality:** at fixed K, optimize the sorted vector of best playable-order counts across cases. Bounded mode tries dominance pruning, integrated search and threshold search before local 2↔2 refinement. Hard kernels skip the bounded proof attempts. In optimal mode, a Rust probe can finish the proof; otherwise the automatic solver can hand off to CP-SAT. The [option and telemetry reference](API_REFERENCE.md#minimals) describes the budgets and how to identify the actual solver.
3. **Per-save minimals:** eligible single queues use `per_save_best`; broad patterns share compact enumeration across saves. The [quality scheduler](../src/quality-scheduler.mjs) serves both Minimals APIs. See [worker allocation](PER_SAVE_MINIMALS.md#quality-workers) for queue order, limits and recovery.

### Rust threshold proof

At fixed K, Rust maximizes the number of rows reaching each successive quality
level. If the current cover already reaches that level on every row, Rust skips
the search unless it still needs to break a final tie by ID. The automatic optimal solver does not
require that ID proof; `qualitySolver: 'rust'` and `'threshold'` retain it.
Within a search branch, Rust stops updating earlier levels once their proven
targets are met and restores their state on backtracking. This shortcut excludes
imported prefix counts, which must already be proven optimal for the same matrix and K.

### CP-SAT quality proof

At fixed K, the [quality model](../src/cpsat-quality-model.mjs) counts original rows
whose best selected solution reaches each quality level. It proves blocks of
levels in ascending order. The base width starts at three and decreases, down
to one, while `(rows + 1) ** width` exceeds `2^45`. Each level's radix is one
plus the smaller of its reachable row count and the last proven count from the
preceding block (initially all rows). The model keeps the base block, then adds
successive levels while the resulting radix product is at most `1e12`. After
checking the optimal objective and bound against the returned cover, it fixes
**each level's count** with a separate equality.

Each quality block first tries `repairHint: true`. Its base search limit is
`D = min(150, max(60, 0.01 × (variables + constraints)))` in CP-SAT deterministic
time units, not wall seconds. Unproved blocks can retry: the first six attempts
use `D, D, D, 2D, 4D, 8D`; the seventh has no deterministic limit. A feasible
cover replaces the hint only if it strictly improves that block's integer
objective. Automatic and explicit CP-SAT optimal requests stop after quality is proved;
a lower-level caller can request a separate stable-ID tie proof.

## Batch engine (`rust/batch-wasm`)

Batch cover preserves placement/order history separately from the PC solver:

The Rust engine separates row clears (`clear_map.rs`), mode rules (`mode.rs`), prepared queues (`queue_cache.rs`), cover search (`cover_dag.rs`) and congruent search (`congruent.rs`). The session state and public engine calls are in `ffi.rs`.

- **2–6 lines (≤15 operations, ≤21-piece queues):** dedicated Rust/WASM search (`batch_wasm.wasm`) handles locked reachability (`Jstris 180` for cover, `TETRIO 180` for congruent), line-clear/mode tracking (with 64-bit clear masks above 10 operations), and queue/Hold coverage in one call.
- **Long queues (≤15 operations, >21 pieces):** Cover sends WASM the prefix needed by the largest accelerated target, plus one piece for Hold when enabled. It maps the result back to every original queue, including duplicates.
- **Target size:** a 2–6-line target has at most 60 cells (15 pieces), so every supported target uses `batch_wasm.wasm`.
- **Cover-percent:** delegates PC existence to the shared PC existence path, truncating >21-piece queues to the board's needed prefix with preserved weights.
