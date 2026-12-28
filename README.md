# sfinder-wasm

Browser-native Rust/WebAssembly engine for Tetris Perfect Clear (PC) and batch
setup/cover analysis. It reproduces the core semantics of `solution-finder`
without requiring `sfinder.jar`, Python, or a server.

- **License:** Apache-2.0
- **External npm dependencies:** none
- **Cover size solvers:** `sizeSolver: 'auto'` starts in Rust/WASM and hands
  large searches to bundled OR-Tools 9.15 CP-SAT based on estimated search
  size or an 8,000-node cap. Bundled HiGHS 1.15.1 MIP is available explicitly
  and replaces CP-SAT when the runtime lacks CP-SAT support.

## Documentation map

- [4.2.1 release notes](RELEASE_NOTES.md) / [Upgrading from 3.3.1](https://github.com/Qnia28/sfinder_wasm/blob/v4.0.0/RELEASE_NOTES.md)
- [한국어 사용자 가이드](SFinder_User_Guide_KO.md) / [English User Guide](SFinder_User_Guide_EN.md)
- [API Reference](docs/API_REFERENCE.md) — Worker and direct JS API contracts
- [Save Expressions](docs/SAVE_EXPRESSIONS.md) — grammar and `saves` vs `minimals` semantics
- [Per-save Minimals](docs/PER_SAVE_MINIMALS.md) — per-save rules and worker options
- [Single-queue Solver](docs/SINGLE_QUEUE_SOLVER.md) — `solve-one`, `solve-all`, `per-save-all`
- [Batch Engine](docs/BATCH_ENGINE.md) — `cover`, `cover-percent`, `congruent`, `congruent-cover`
- [Architecture](docs/ARCHITECTURE.md) — Rust/WASM and JS module layout
- [Deployment](docs/DEPLOYMENT.md) — installation, bundling, and COOP/COEP headers
- [HiGHS Integration](HIGHS_INTEGRATION_AND_LICENSE.md) / [ORTools Integration](ORTOOLS_INTEGRATION_AND_LICENSE.md) / [Third-party Notices](THIRD_PARTY_NOTICES.md)

## Supported operations

All PC and Batch operations support target heights from **2 through 6 lines**.
PC searches use **Jstris 180** rotations and kicks, matching the `sfinder-man`
wrapper. Standalone SFinder defaults to SRS with 90° turns only.

### PC Worker (`src/pc-worker-runtime.mjs`)

| Worker `kind` | Purpose |
|---|---|
| `path` | All distinct PC solutions for a pattern, coverage-ranked as Fumen pages |
| `chance` | PC success count/rate and failed queues |
| `saves` | Queue-level save-condition analysis, preserving duplicate pieces |
| `minimals` | Minimum-size cover with placement quality optimization |
| `per-save-minimals` | Independent minimals for every savable piece |
| `solve-one` | One preferred exact solution for a concrete queue |
| `solve-all` | Every exact solution for a concrete queue |
| `per-save-all` | Every exact solution grouped by the one saved piece |

### Batch Worker (`src/batch-worker-runtime.mjs`)

| Worker `kind` | Purpose |
|---|---|
| `cover` | Operation-order-aware queue coverage for target Fumens |
| `cover-percent` | Cover rate plus PC solve rate for each target drawing |
| `congruent` | Alternate piece decompositions of a fill region |
| `congruent-cover` | Congruent generation plus queue coverage |

## Installation

Extract the ZIP and keep `src/` and `wasm/` together. No npm install is needed.
The package includes the Fumen codec, solvers and legal-board assets:

```text
wasm/pc_wasm.wasm
wasm/batch_wasm.wasm
wasm/highs.wasm
wasm/legal_boards_4.lgb
src/vendor/ortools/*
src/vendor/tetris-fumen/*
```

See [Deployment](docs/DEPLOYMENT.md) for browser bundling and COOP/COEP setup.
To rebuild WASM, get `rust/` and `scripts/` from the [main branch](https://github.com/Qnia28/sfinder_wasm/tree/main).
The distribution ZIP includes the compiled assets but omits these source directories.

## Quick start (Worker API)

### Browser (Web Worker)

```js
import { createPcWorkerClient } from './src/pc-worker-client.mjs';

const client = createPcWorkerClient();
try {
  const result = await client.request('chance', {
    sourceFumen: 'v115@...',
    pattern: '*p7',
    clear: 4,
    useHold: true,
  });
  console.log(result.percent, result.failedQueues);
} finally {
  client.dispose();
}
```

For Batch commands, use `createBatchWorkerClient()` from
`src/batch-worker-client.mjs`.

Both clients accept `{ onProgress, signal }` as the third argument to
`request()`. A progress notification does not settle the request. For raw
workers, match the request ID and wait for `type: 'result'` or `type: 'error'`;
see the [v2 wire contract](docs/API_REFERENCE.md#worker-protocol-v2).

### Node / direct async dispatch

```js
import { runPcWorkerRequest } from './src/pc-worker-runtime.mjs';

const result = await runPcWorkerRequest({
  kind: 'minimals',
  input: {
    sourceFumen: 'v115@...',
    pattern: '*p7',
    clear: 4,
    wantedSave: 'ALL',
    sizeSolver: 'auto',
    quality: 'bounded',
  },
});
```

`runBatchWorkerRequest()` in `src/batch-worker-runtime.mjs` provides the same
dispatch interface for batch commands. Lower-level feature functions that accept
an explicit solver are documented in [API Reference](docs/API_REFERENCE.md).

## Queue pattern syntax

```text
TOILJSZ                 concrete queue
*p7                     all 7-piece permutations
[JSZO]!                 all permutations of listed pieces
[LJISZ]p4               4-piece permutations from listed pieces
[^TIL]!                 exclusion set
I[JS]![TO]!,*p2         comma-joined stages
TI,[JOS]!,*p2;TO,[IJS]!,*p2   semicolon-separated branches
```

- Semicolon branches stay distinct analysis cases even if two branches expand to
  the same queue string.
- Malformed patterns raise an error instead of being silently coerced.
- Single-queue commands (`solve-one`, `solve-all`, `per-save-all`) require a
  concrete queue, not pattern syntax.

## Save expressions

`saves` and `minimals` evaluate save expressions at different levels:

- **`saves` (queue-level):** collects all exact save outcomes for a queue first,
  then evaluates the expression against that set. `TI` (one outcome has both)
  differs from `T&&I` (both are saveable, possibly via different outcomes), and
  `^T` differs from `!T`. Comma-separated strings or arrays evaluate multiple
  expressions in one shared pass; `expression#alias` sets display metadata.
- **`minimals` (solution-level):** filters each concrete solution by its own
  exact saved multiset (`T`, `TT`, `TTT` are distinct; regex sees exact
  multiplicity). Omitted `wantedSave`, `""`, and `"ALL"` disable filtering.

See [Save Expressions](docs/SAVE_EXPRESSIONS.md) for full grammar and precedence.

## Minimals: cover size and placement quality

By default `minimalCount` is the proven minimum number of solutions covering every successful case. At that size, `quality: 'bounded'` (default) attempts a proof and refines the cover if needed. Choose `'optimal'` to require a proof, or `'refine'` for local improvement. `qualityProven` reports whether the result has optimal [placement quality](docs/API_REFERENCE.md#placement-quality), a rating of how easy the solutions are to play. Tied covers can differ.

For `minimals` only, `sizeTimeLimitMs: 30000` gives the size solver 30 seconds starting at matrix reduction. Use it with `sizeSolver: 'auto'` and `quality: 'bounded'` or `'refine'`. If `sizeProven` is false, all successful cases are covered, `minimalCount` is `null` and the minimum lies between `sizeLowerBound` and `coverCount`.

Enumeration and quality are outside the budget, and Rust can overrun it. Machine speed affects proof completion. Longer limits can increase CP-SAT memory use on large inputs.

Use `sizeSolver` to choose the size solver and `qualitySolver` to choose the proof engine for optimal quality. See the [options and diagnostics](docs/API_REFERENCE.md#minimals).

## Batch engine summary

- **Cover (`Jstris 180`):** exact locked reachability, line-clear/order-aware
  coverage, T-spin modes (`tsm`, `tss`, `tsd`, `tst`), and automatic unfolding
  of continuous multi-page operation histories (e.g., `spin --split yes`).
- **Cover-percent:** computes cover rate and PC solve rate per target drawing,
  including queues longer than 21 pieces.
- **Congruent / Congruent-cover (`TETRIO 180`):** enumerates alternate piece
  decompositions of a fill region up to `maxSolutions` solutions across pages,
  optionally followed by Jstris-180 queue coverage.

## License and redistribution

`sfinder-wasm` is licensed under **Apache-2.0** (see `LICENSE`). Preserve
`LICENSE`, `NOTICE`, `THIRD_PARTY_NOTICES.md`, and `third_party/` when
redistributing bundled HiGHS and OR-Tools assets.
