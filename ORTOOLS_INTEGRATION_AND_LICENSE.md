# ORTools integration and runtime setup

`sizeSolver` accepts `'auto'` (default), `'rust'`, `'highs'`, or `'cpsat'`, case-insensitively.
If Rust kernelization solves the cover, `diagnostics.size.resolved === 'kernel'`.
Otherwise, `'auto'` starts the proof in Rust. If the estimated search is too
large or Rust reaches 8,000 nodes without proving K, OR-Tools CP-SAT takes
over the same kernel. The automatic handoff uses HiGHS when the
runtime lacks CP-SAT support. Solver selection leaves the exact K objective,
quality hardness classification and bounded quality budgets unchanged.

## Solver and proof

Official OR-Tools 9.15 commit: 551ad10d94835c99e5e1e684500d3db398c0e345.
WASM bridge/API port commit: a16c07886b1db846248a477ed5c06ba93c484493
(Axelwickm/or-tools-wasm).

Profile: numWorkers=2, subsolvers=['max_lp'], randomSeed=1,
addZeroHalfCuts=true, useSatInprocessing=false. No time cap applies unless
a minimals request sets sizeTimeLimitMs. Only OPTIMAL with matching objective and
lower bound is accepted. Selected IDs, forced IDs, uniqueness and all kernel rows
are checked. A failed proof throws instead of returning an approximate minimalCount.
With sizeTimeLimitMs, if CP-SAT is unavailable, times out or fails, the request
keeps the Rust cover without starting HiGHS, and minimalCount is null. The
fallback and error rules below apply to requests without this limit.

Each solve owns a disposable Worker, lazily loads CP-SAT, terminates its
Emscripten pthreads, and closes the Worker on success/error. Repeated/concurrent
calls do not share a CP-SAT instance. The public WorkerClient serializes
requests; cancellation terminates its worker tree. Use this client for cancellation.

## Browser and Node setup

For ORTools, browsers need WebAssembly SIMD128, WebAssembly JSPI
(promising/Suspending), SharedArrayBuffer and cross-origin isolation.
Serve HTTPS or localhost with:

    Cross-Origin-Opener-Policy: same-origin
    Cross-Origin-Embedder-Policy: require-corp

Assets must be same-origin or satisfy the embedder policy. Only JSPI assets are included; there
is no Asyncify runtime. Before an Auto ORTools solve, check JSPI, SharedArrayBuffer
and browser cross-origin isolation. If any is unavailable (including deployments
without COOP/COEP), use HiGHS for that kernel. No ORTools Worker or runtime is loaded
on this fallback path. In Node, cross-origin isolation is not required.

Node and browser Workers use different runtime JavaScript files but share
`src/vendor/ortools/wasm/cp_sat_runtime.wasm`. Keep this file when packaging for Node.
Both JavaScript loaders are patched to preallocate at most two Emscripten
pthreads. CP-SAT still uses two search workers for size and one for quality.

Explicit `sizeSolver: 'cpsat'` still reports an unsupported-environment error; explicit
`'rust'`/`'highs'` choices are unchanged. This is a capability fallback, not a catch-all
retry: missing assets, worker/load errors, failed solves and invalid proofs remain
errors. Keep both HiGHS and OR-Tools assets in a deployment that supports `'auto'`.
Fallback results report `diagnostics.size.requested === 'auto'` and `diagnostics.size.resolved === 'highs'`. The K proof and
quality settings remain unchanged.

Frontend integration: use `sizeSolver: 'auto'` when the application must run with or
without COOP/COEP. Those headers improve backend availability; they are not a
requirement for the HiGHS fallback. Do not disable `'auto'` solely because isolation
is unavailable. Surface explicit OR-Tools support errors when users force that mode.

For Node 24.13.0, use:

    node --experimental-wasm-stack-switching your-script.mjs

Node Worker options use empty execArgv: V8 flags are inherited by worker isolates,
while explicitly supplying experimental V8 flags in Worker options is rejected.

## Assets and bundling

Keep src/cpsat-size-solver.mjs, src/cpsat-size.worker.mjs and
src/vendor/ortools/ together. Browser and Node use separate glue files that
load the same `src/vendor/ortools/wasm/cp_sat_runtime.wasm` binary.

Use the factory in `src/pc-worker-client.mjs` for browser Worker integration.
The sfinder adapter owns its Worker. Browser deployments use the browser glue;
Node deployments use the separate Node glue.

## Quality

K and coverage remain exact. The bounded `quality: 'bounded'` result can change when
the size solver supplies a different exact-K witness. Rust remains selectable.
Use `quality: 'optimal'` for the complete fixed-K quality proof.

## Licenses and redistribution

Project-owned source is Apache-2.0. OR-Tools and the port are Apache-2.0.
Other bundled components retain their own licenses, including Eigen MPL-2.0
source and Rust runtime notices. Historical tetra-tools use is recorded as
reference-only with no source/crate linked.

Preserve LICENSE, NOTICE, THIRD_PARTY_NOTICES.md and third_party/.
See `THIRD_PARTY_NOTICES.md` and `third_party/ORTools/Eigen/SOURCE.md` for
component notices and the supplied Eigen source.
