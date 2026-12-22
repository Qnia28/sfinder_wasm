# sfinder-wasm 4.1.0

- `sfinder-wasm` now bundles `tetris-fumen` 1.1.3 as ES modules under `src/vendor/tetris-fumen/` and has no external npm dependencies.
- Large pattern searches (`path`, `chance`, `saves`, `minimals`, `per-save-minimals`) can run faster and use less memory. `chance` count mode reuses large search graphs across batches, and Batch `cover` runs faster.
- With `sizeSolver: 'auto'`, CP-SAT takes over the same reduced problem if Rust cannot prove the minimum cover size K within 2,000,000 states. Runtimes without CP-SAT support use HiGHS. Explicit `'rust'` limits its memo table to about 512 MiB.
- Workers reject unknown input keys, boolean options require booleans, and line breaks separate pattern branches. PC and congruent searches now explain invalid cell counts and short patterns. `minimals` distinguishes missing PC solutions from an unmatched `wantedSave` filter.

Download **`sfinder-wasm-4.1.0.zip`** for the ready-to-use distribution. Verify it against `SHA256SUMS.txt`; `FILES.json` lists the size and SHA-256 of each file inside. Keep the license notices and supplied third-party sources when redistributing.

## Migrating from 4.0.x to 4.1.0

- **Check the board and pattern before requesting a PC.** `path`, `chance`, `saves` and `minimals` throw `RangeError` if the number of empty cells is not a positive multiple of four, or the pattern has fewer than `empty / 4` pieces. `cover-percent` still accepts filled drawings. Valid searches with no solutions still return zero solutions or 0%, except for `minimals`.
- **Check fill count and pattern length.** `congruent` and `congruent-cover` now throw `RangeError` if no page meets [both requirements](https://github.com/Qnia28/sfinder_wasm/blob/v4.1.0/docs/API_REFERENCE.md#congruent). Zero fill remains valid.
- **Match the `no minimal:` prefix.** `minimals` still throws `Error`. The message now distinguishes `no minimal: no PC solutions found for the given board and pattern` from `no minimal: no PC solutions matched wantedSave (...)`.
- **Remove extra Worker input keys.** The PC and Batch dispatchers require an input object and reject [unknown options](https://github.com/Qnia28/sfinder_wasm/blob/v4.1.0/docs/API_REFERENCE.md#allowed-worker-input-keys) such as `useHlod`, `drop`, `page` and `startingB2B` with `RangeError`, even if their value is `undefined`. Keep metadata outside `input`.
- **Use booleans.** Worker and direct feature calls reject strings such as `"false"` and `"avoid"`, numbers and `null` for `useHold` and `blueGarbage` with `RangeError`, as for `mirror`.
- **Check multiline patterns.** CR and LF now separate branches like `;`. Previously they joined lines into one queue. To keep one queue, put the pieces on one line.
- **Avoid cover-size memory traps.** If Rust has not proved K after 2,000,000 states, `sizeSolver: 'auto'` hands the same kernel to CP-SAT (or HiGHS when unavailable). Explicit `'rust'` keeps searching with a memo table capped at about 512 MiB. `quality: 'optimal'` can still take over 15 minutes on large problems; use `'bounded'` or `'refine'` to limit quality search time.
- **Skip `npm ci` for sfinder-wasm.** The distribution now includes `tetris-fumen`. Deploy the entire `src/` directory, including `src/vendor/tetris-fumen/`, alongside `wasm/`. If your own code imports `tetris-fumen` by package name, declare it as a dependency of your application.
