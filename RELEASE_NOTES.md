# sfinder-wasm 4.0.1

- PC commands now include the locked piece on the first Fumen page.
- `congruent` and `congruent-cover` now find placements that span rows cleared earlier in the setup.
- Pattern searches that exceed the graph limit stop with `PatternSearchLimitError` (`PATTERN_DAG_LIMIT`). Shorten the pattern or fill more cells. After a WASM trap, the PC Worker uses a fresh instance for the next request.
- Invalid inputs are caught earlier. Pattern and CP-SAT errors give more specific guidance, and CP-SAT size errors no longer include a Worker stack trace.

Download **`sfinder-wasm-4.0.1.zip`** for the ready-to-use distribution. Verify it against `SHA256SUMS.txt`; `FILES.json` lists the size and SHA-256 of each file inside. Keep the license notices and supplied third-party sources when redistributing.
