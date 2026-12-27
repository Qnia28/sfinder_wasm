# HiGHS integration and redistribution notes

This document describes the **current** HiGHS integration in sfinder-wasm. It is
not a release-history document.

## Purpose

By default Minimals proves the exact minimum number of solutions K. After cover
kernelization, the production solver can prove the remaining cover size with:

- the Rust/WASM cover-size solver; or
- optimized OR-Tools 9.15 CP-SAT, explicitly or on handoff from Rust; or
- HiGHS 1.15.1 MIP selected explicitly or as Auto's CP-SAT capability fallback.

`sizeSolver` accepts `'auto'`, `'rust'`, `'highs'`, or `'cpsat'` (case-insensitive values).
When JSPI, `SharedArrayBuffer`, or browser cross-origin isolation is unavailable,
`'auto'` uses HiGHS in place of CP-SAT when Rust hands off a large search.
HiGHS is lazy-loaded; deploy its assets for `'auto'`'s fallback even if most users
can run CP-SAT.

`quality` and `qualitySolver` are independent of `sizeSolver`. They control
the quality search at size K and never make K approximate. With
`sizeTimeLimitMs`, a request may return without a proven K and never starts HiGHS.

## Bundled files

```text
src/highs-size-solver.mjs     sfinder-wasm HiGHS adapter
src/vendor/highs.mjs          adapted highs-js 1.15.1 Emscripten wrapper
wasm/highs.wasm               HiGHS 1.15.1 WebAssembly binary
third_party/highs-js.LICENSE  highs-js MIT license
third_party/HiGHS.LICENSE     HiGHS MIT license
third_party/HiGHS-THIRD_PARTY_NOTICES.md
third_party/HiGHS-third-party/*
third_party/source/HiGHS-1.15.1.zip  original HiGHS source archive
```

`src/vendor/highs.mjs` is derived from the upstream highs-js runtime so it can be
loaded as an ES module in the browser/Vite-style asset environment. Its upstream
MIT notice is retained in `third_party/highs-js.LICENSE`.

## HiGHS third-party components

HiGHS 1.15.1 ships its own `THIRD_PARTY_NOTICES.md`. sfinder-wasm preserves that
file verbatim at:

```text
third_party/HiGHS-THIRD_PARTY_NOTICES.md
```

The individual upstream license texts are also exposed under:

```text
third_party/HiGHS-third-party/
```

For the library configuration used by highs-js 1.15.1, `pdqsort` and
`filereaderlp` are the most directly relevant embedded notices. HIPO components
(AMD/METIS/RCM) are disabled by default; zstr is disabled by `-DZLIB=OFF`; CLI11
belongs to the command-line executable path rather than the library interface.
The full upstream notice set is retained with the bundled binary.

## Runtime loading

`src/highs-size-solver.mjs` resolves `src/vendor/highs.mjs` and `wasm/highs.wasm`
only when the selected minimals path actually needs HiGHS. Browser deployments
must therefore ensure that `highs.wasm` is emitted as an addressable asset and
served as binary content. The wrapper has an ArrayBuffer fallback if streaming
WebAssembly instantiation is unavailable.

HiGHS memory is allowed to grow. Hard 4-line global-minimals cases can use
hundreds of MiB, so callers should treat HiGHS as a heavyweight, exceptional
backend rather than a routine dependency.

## Redistribution

When redistributing `highs.wasm` or `src/vendor/highs.mjs`, retain:

1. `third_party/highs-js.LICENSE`;
2. `third_party/HiGHS.LICENSE`;
3. `third_party/HiGHS-THIRD_PARTY_NOTICES.md`;
4. relevant files under `third_party/HiGHS-third-party/`;
5. the project `THIRD_PARTY_NOTICES.md`.

See `THIRD_PARTY_NOTICES.md` for the complete project-wide notice inventory.
