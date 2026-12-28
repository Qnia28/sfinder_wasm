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

- **Single concrete queue:** with `sizeSolver: 'auto'` and bounded quality (or optimal quality with `qualitySolver` set to `'auto'` or `'rust'`), the bundled solver can use `per_save_best` directly (no cover matrix). It picks the lowest [difficulty](API_REFERENCE.md#placement-quality), then the most playable piece orders, then the first canonical key. For any single queue, `placementQuality` is the quality (1–4) of the selected solution, or `null` if that piece cannot be saved. It is always `null` for several queues.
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

With `quality: 'optimal'` and `qualitySolver: 'auto'`, the solver may choose any cover with the minimum K and optimal quality vector for each save group. The selected solutions are presented in descending coverage order, breaking ties by ascending canonical key.

## Quality workers

The caller proves K and runs the exact probes first. The remaining Rust and
CP-SAT proofs share a worker budget. `qualityWorkers: 'auto'` uses half the
reported logical cores (rounded down, minimum one, maximum four); `1`–`4`
applies an additional cap. `0` processes saves serially without batching.
Bounded searches stay serial.

Each save uses the [same policy options as Minimals](API_REFERENCE.md#minimals).
With CP-SAT available, batched automatic proofs start in display order.
All saves finish their first 50,000-state Rust pass before any save starts
CP-SAT. Unfinished saves then take slots in descending matrix entry count,
breaking ties in display order. Each keeps one slot through its remaining
[proof steps](ARCHITECTURE.md#automatic-quality-scheduling): CP-SAT for up to
5 deterministic time units, a fresh Rust search for up to 500,000 states,
then CP-SAT to completion. Even the last save runs only one engine at a time.

Worker scheduling preserves minimum size and optimal quality; equally optimal
covers may differ. Opt-in `telemetry` reports the probe and proof in
`results[piece].diagnostics.telemetry`. Canceling via `AbortSignal`
or `client.cancel()` terminates request-owned workers. See
[API Reference](API_REFERENCE.md#per-save-minimals) for the output schema.
