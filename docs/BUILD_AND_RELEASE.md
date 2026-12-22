# Building sfinder-wasm 4.1.0

This guide applies to the source repository. The user distribution ZIP includes
ready-to-use JavaScript, WASM and data assets; it excludes Rust source, build
scripts and this guide. For installation and runtime requirements, see
[Deployment](DEPLOYMENT.md).

## Requirements

- Node.js for JavaScript tests. The Fumen codec is bundled under `src/vendor/tetris-fumen/`.
- Rust 1.90.0 (the release build toolchain) and Cargo, with `rustup target add wasm32-unknown-unknown`.
- Bash and standard shell utilities; on Windows use a suitable Bash environment.

The Rust workspace contains `pc-core`, `pc-wasm`, `batch-wasm`, and `legal-gen`.
It has no external crate dependencies. Run the following commands from the
repository root.

## Compile the PC and batch engines

```sh
bash scripts/build-wasm.sh
```

This compiles the release profile for `wasm32-unknown-unknown` and updates:

```text
wasm/pc_wasm.wasm
wasm/batch_wasm.wasm
```

Product tests that use the research-only ABI need the separate binaries in
`tools/research-wasm/`. Rebuild those with `bash scripts/build-research-wasm.sh`;
they are not distribution assets.

## Generate the legal-board data

```sh
bash scripts/generate-legal.sh
```

This runs `rust/legal-gen`, writes intermediate data under `rust/generated/`,
and updates `wasm/legal_boards_4.lgb`.

## Third-party solver assets

These scripts rebuild the project's Rust engines, not HiGHS or ORTools.
Keep the bundled `wasm/highs.wasm`, `src/vendor/highs.mjs`, and
`src/vendor/ortools/` assets together. Their versions, runtime requirements and
notices are described in [HiGHS integration](../HIGHS_INTEGRATION_AND_LICENSE.md),
[ORTools integration](../ORTOOLS_INTEGRATION_AND_LICENSE.md), and
[third-party notices](../THIRD_PARTY_NOTICES.md).

## Distribution ZIP

The committed `.gitattributes` excludes Rust sources, scripts, tests, tools,
and development-only documentation from `git archive`. After review,
package the approved commit using the manifest from testing those exact bytes:

```sh
python tools/package-release.py --commit APPROVED_COMMIT --version 4.1.0 \
  --out RELEASE_DIR --tested-runtime tested-runtime.json --notes RELEASE_NOTES.md
```

`--tested-runtime` takes a UTF-8 JSON manifest from the test run:

```json
{
  "sourceCommit": "<full tested commit ID>",
  "files": [
    {"path": "src/pc.worker.mjs", "sha256": "<64 lowercase hex digits>", "release": true},
    {"path": "tests/request-contract.test.mjs", "sha256": "<64 lowercase hex digits>", "release": false}
  ]
}
```

Use repository-relative paths with `/` and hash the exact tested bytes.
The entries marked `release: true` must match every ZIP file path and digest
after stripping the archive's top-level directory.

Replace `APPROVED_COMMIT` with the reviewed commit ID and `RELEASE_DIR` with
a new directory outside the tracked source tree. The packager writes
`sfinder-wasm-4.1.0.zip` without rebuilding binaries. Preserve the license notices
and supplied Eigen and HiGHS sources. Check `FILES.json` and `SHA256SUMS.txt`
before publishing.
