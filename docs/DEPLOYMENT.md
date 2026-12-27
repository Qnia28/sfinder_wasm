# Installation and deployment

## Install

Extract the distribution ZIP. The Fumen codec is bundled as ES modules under
`src/vendor/tetris-fumen/`, alongside the solver modules. The ZIP also includes
the solver binaries and legal-board data. No npm install, Java, Python or Rust
toolchain is required.

## Browser applications

Use the Worker clients shown in [the README](../README.md#quick-start-worker-api)
to keep solver work off the UI thread. Serve the application through HTTP(S),
rather than opening files with `file://`.

Preserve the relative layout of `src/` and `wasm/`, including Worker modules,
`src/vendor/`, and all WASM/data files. Configure your application's bundler to
include assets referenced by module-relative URLs. Serve `.wasm` files as
`application/wasm`.

For ORTools, use a browser supporting WebAssembly SIMD128, WebAssembly JSPI and SharedArrayBuffer.
Serve HTTPS or localhost with these response headers:

```text
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
```

Assets must be same-origin or satisfy that embedder policy. When JSPI,
SharedArrayBuffer or cross-origin isolation is unavailable, `sizeSolver: 'auto'`
uses HiGHS in place of CP-SAT for large searches handed off by Rust.
Explicit `sizeSolver: 'cpsat'` reports an
unsupported-environment error.
See [ORTools setup](../ORTOOLS_INTEGRATION_AND_LICENSE.md).

## Node applications

Use ES modules and the direct runtime APIs in [the API reference](API_REFERENCE.md).
For Node 24.13 with ORTools, start your application with:

```sh
node --experimental-wasm-stack-switching your-script.mjs
```

Node does not require browser cross-origin isolation headers. Keep the Node
ORTools glue and binaries under `src/vendor/ortools/`.

In Node 24, a [V8 bug](https://github.com/nodejs/node/issues/66366) can rarely
abort a process that starts and stops many WASM Workers, with `SIGTRAP` or an
error such as `Check failed: jit_page.has_value()`. For large batches of
`quality: 'optimal'` requests, turn off WebAssembly code collection:

```sh
node --experimental-wasm-stack-switching --no-wasm-code-gc your-script.mjs
```

In our tests on Node 24.13.0 this stopped the aborts without a clear change in
peak memory. V8 then keeps unused compiled code, so watch memory in processes
that run for a long time.

## Cancellation and assets

Optimal quality requests can run until a complete proof is found. Use the Worker
client's `AbortSignal` or `cancel()` to stop a request, and `dispose()` when the
client is no longer needed.

The PC and Batch Workers reuse WASM linear memory. A large search can grow it, and
finishing the request does not shrink it. To release that memory, terminate
the Worker with `dispose()`, or use `cancel()` to start a fresh Worker while
keeping the client. Both reject active and queued requests.

Deploy the runtime and its assets together. Preserve `LICENSE`, `NOTICE`,
`THIRD_PARTY_NOTICES.md`, and `third_party/` when redistributing; the supplied
third-party source accompanies the bundled components' licensing requirements.
