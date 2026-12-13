# Per-save minimals

`per-save-minimals` computes an independent minimum-cover set for each piece (`T`, `I`, `L`, `J`, `O`, `S`, `Z`) that can be left unused by a `P + 1` queue.
Only the one unused queue piece counts. `saves` and filtered `minimals` also count undrawn pieces from the final bag, so their per-piece success counts can differ.

## Input geometry

`clear` must be an integer in `2..6`. The board is analyzed exactly as supplied.

```text
remainingCells      = clear * 10 - occupiedCells
piecesNeeded        = remainingCells / 4
expectedQueueLength = piecesNeeded + 1
```

A request is valid only when the board fits within `clear` rows, `remainingCells` is a positive multiple of 4, and every expanded queue has length `expectedQueueLength`.

## Single queue vs pattern input

- **Single concrete queue:** with `sizeSolver: 'auto'` and bounded quality (or optimal quality with `qualitySolver` set to `'auto'` or `'rust'`), the bundled solver can use `per_save_best` directly (no cover matrix). It maximizes `playableOrderCount` and breaks ties by canonical key.
- **Pattern input:** solves an independent minimum-cover problem per saved piece using the same size and quality options as `minimals`. Broad patterns share one compact enumeration across all 7 groups.
- **Diagnostics:** each `results[piece]` includes a uniform `diagnostics` object (`cover-policy.mjs`). Pieces with `success === 0` still preserve the caller's `diagnostics.size.requested` with `diagnostics.size.resolved === null` (or `'direct'` on the single-queue direct path).

## Save rate, guarantee, and PC 0%

Save rate is conditional on PC success:

```text
P       = cases with any PC solution
S[p]    = cases with a PC solution that saves p
rate    = |S[p]| / |P|
guar    = |P| > 0 && |S[p]| == |P|
```

PC 0% is a valid result (not an error): `pcSuccess = 0`, `pcRate = 0` (for non-empty cases), every piece has `success = 0`, `saveRate = null`, `guaranteed = false`, `minimalCount = 0`, and `fumen` contains only the intro page.

For a save group solved with `quality: 'optimal'` and the automatic quality solver, the Rust threshold search may choose any cover with the same minimum K and optimal quality vector. The selected solutions are still presented in descending coverage order, breaking ties by ascending canonical key.

## Quality workers

The caller proves K and runs the exact probes first. The remaining Rust and
CP-SAT proofs share a worker budget. `qualityWorkers: 'auto'` uses half the
reported logical cores (rounded down, minimum one, maximum four); `1`–`4`
applies an additional cap. `0` processes saves serially, using the automatic
budget within each save. Bounded searches stay serial.

Each save uses the [same policy options as Minimals](API_REFERENCE.md#minimals).
With the automatic optimal solver, Rust-first jobs retain save display order. CP-SAT-first jobs
and jobs waiting to switch to CP-SAT each prioritize larger matrices by entry
count. By default, a save goes directly to CP-SAT or hands off after its Rust
state budget runs out. A spare worker waits if there is no other save to run.
If CP fails or returns without a complete proof and no Rust search is running,
Rust retries from the original seed without a state limit.

If a CP-only proof reports no new model, stage or attempt boundary for
**480 seconds for direct CP-SAT handoff** or **240 seconds for other handoff tiers**, Rust can start
alongside it, even when the usual
combined budget is full. This is a recovery timer, not a CP deadline. It still respects
the Rust worker limit and caps the combined count at the reported logical
cores (at least two).

The timer measures silence since the last accepted heartbeat, not total proof
duration. A single native solve longer than the threshold can still trigger
recovery. A heartbeat does not stop a Rust recovery that has already started.

Worker scheduling preserves minimum size and optimal quality; equally optimal
covers may differ. Opt-in `telemetry` reports the probe and proof in
`results[piece].diagnostics.telemetry`. Canceling via `AbortSignal`
or `client.cancel()` terminates request-owned workers. See
[API Reference](API_REFERENCE.md#per-save-minimals) for the output schema.
