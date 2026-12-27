# sfinder-wasm 4.2.0

- **Faster minimum covers:** The Rust size search now uses a stronger lower bound and hands off to CP-SAT only when it expects a long search. In CI, 15 `*p7` boards that previously needed CP-SAT dropped from 6.3 to 1.05 seconds on average.
- **Time limit for the minimum size:** `minimals` accepts `sizeTimeLimitMs`. If the minimum cannot be proved in time, it returns a cover of every successful case and a proven lower bound. Without this option, the size proof is still required. See [minimals](https://github.com/Qnia28/sfinder_wasm/blob/v4.2.0/docs/API_REFERENCE.md#minimals).
- **Faster `quality: 'optimal'`:** Candidates that cannot improve the result are removed before either solver runs. One hard board that took over 20 minutes now takes 12 seconds in CI. Very large patterns, such as `*p3,*p4` without a save filter, can still take more than 15 minutes.
- **One quality engine at a time:** If the initial probe is inconclusive and CP-SAT is available, Auto alternates between Rust and CP-SAT using fixed work limits, so results do not depend on machine speed and parallel processes compete less for cores. Different saves can still run in parallel. Minimum K and optimal quality are unchanged; equally good solutions may differ. A few boards that only Rust solves quickly take several seconds longer. See [automatic scheduling](https://github.com/Qnia28/sfinder_wasm/blob/v4.2.0/docs/ARCHITECTURE.md#automatic-quality-scheduling).
- **Larger `chance` and `cover-percent` searches:** Patterns that exceeded the search graph limit are now split by first placement. In CI, 9-piece `*p7,*p2` finished in 22–28 seconds. `PatternSearchLimitError` remains for searches beyond the new work limit.
- **Long patterns:** `path`, and `minimals` without `wantedSave`, now search only the pieces a PC can use and scale the counts, so long patterns no longer hit the expansion limit just because of their unused tail.
- **Complete `congruent` and `congruent-cover` results:** When a drawing repeats a piece type, its cells can split into pieces in several ways. Earlier versions kept only the first split, so some solutions, orders and covered queues were missing, and `count` could disagree with the other output modes.
- **Exact `cover-percent` coverage:** Each drawing and the overall total now count every queue that can build a drawing in any split. Cover values can therefore rise from 4.1.0 and exceed `ezcoverpercent`. Both output modes now round and rank identically.
- **Faster pattern enumeration:** `path`, `minimals` and `per-save-minimals` skip pieces that no input queue can play at each step.
- **Lower peak WASM memory:** Large pattern searches use about 670 MiB less for 8-piece `chance` and `saves`, and 210 MiB less for 9-piece `chance` in local `*p7,*p2` tests.
- `congruent-cover` in `count` mode no longer hits the expansion limit because of pages it skips.
- The Batch Worker now recovers after running out of WASM memory, as the PC Worker does.
- `per-save-minimals` checks the queue length before expanding the pattern, so an oversized pattern of the wrong length now reports the length error.
- For direct JS calls returning a solution from pattern enumeration, `solution.orderCount` now counts only distinct orders playable by at least one input queue. Worker responses, per-queue counts and the quality criteria are unchanged.
- Direct calls to `calculatePath`, `calculateMinimals` and `calculatePerSaveMinimalsAsync` now reject cells above the target height, as the Workers do. `solution.saved` matches its save group in per-save results and is always unassigned (`7`) in `calculateMinimals`.
- Large Node 24 batches can add `--no-wasm-code-gc` to avoid rare process aborts caused by a V8 bug. See [Node applications](https://github.com/Qnia28/sfinder_wasm/blob/v4.2.0/docs/DEPLOYMENT.md#node-applications).

Download **`sfinder-wasm-4.2.0.zip`** for the ready-to-use distribution. Verify it against `SHA256SUMS.txt`; `FILES.json` lists the size and SHA-256 of each file inside. Keep the license notices and supplied third-party sources when redistributing.

## Migrating from 4.1.0 to 4.2.0

Upgrading from 4.0.x? Read the [4.1.0 migration notes](https://github.com/Qnia28/sfinder_wasm/blob/v4.1.0/RELEASE_NOTES.md#migrating-from-40x-to-410) first.

- **Match `congruent-cover` targets by `base` and `key`.** `targets` can now contain several entries for one drawing, so do not pair it with `solutions` by index. With `mirror: true`, mirrored targets keep the original `key` but have a mirrored `base`.
- **Update telemetry readers.** Optimal `diagnostics.telemetry` is now schema 3. It adds the finishing `step` and cumulative `cpsat.deterministicTime` and removes `threshold.stateBudget`, `threshold.stallRescued` and `cpsat.handoffTier`. `threshold.budgetExhausted` reports whether either Rust threshold search reached its state limit. Bounded telemetry is unchanged.
