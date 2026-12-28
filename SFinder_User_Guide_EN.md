# sfinder-wasm User Guide

This guide describes the current `sfinder-wasm` browser/JavaScript engine from a user perspective.

## Choosing a feature

| Goal | Feature (`kind`) |
|---|---|
| Every distinct PC solution for a pattern, ranked by coverage | `path` |
| PC success rate and failed queues for a pattern | `chance` |
| Success rate for save conditions | `saves` |
| Smallest solution set covering successful cases | `minimals` |
| Independent minimals for each saved piece (T/I/L/J/O/S/Z) | `per-save-minimals` |
| One preferred solution for one concrete queue | `solve-one` |
| Every solution for one concrete queue | `solve-all` |
| Every P+1 solution grouped by saved piece | `per-save-all` |
| Queue coverage of supplied target placements | `cover` |
| Cover rate plus PC solve rate per target drawing | `cover-percent` |
| Alternate piece decompositions of a fill region | `congruent` |
| Congruent alternatives plus queue coverage | `congruent-cover` |

## Common inputs

Both clients accept `client.request(kind, input, { onProgress, signal })`.
`onProgress({ phase, detail })` reports the stages the request actually uses;
for example, `ready` includes the prepared PC height in `detail.clear`.
Request errors have a name and message and may carry a `code` and `details`.
Cancelling an active job still terminates the worker. See the [v2 envelopes and fixed-K WASM changes](docs/API_REFERENCE.md#worker-protocol-v2) for raw integrations.

- Use only the [input keys for the selected Worker command](docs/API_REFERENCE.md#allowed-worker-input-keys). Extra keys cause `RangeError` even if set to `undefined`. Keep `signal` and `onProgress` in the third argument.
- In Worker and direct calls, use `true` or `false` for `useHold`, `blueGarbage` and `mirror`. Strings such as `"false"`, numbers and `null` cause `RangeError`.
- Set the height with `clear` (**2 through 6**, default `4`). Single-queue commands and `per-save-minimals` also return it as `clear`. Blocks above the selected height are rejected.
- For `path`, `chance`, `saves` and `minimals`, the number of empty cells must be a positive multiple of four. Supply at least one piece per four empty cells (e.g. six pieces for 24 cells). A filled board, incompatible cell count or short pattern causes `RangeError`. Valid searches with no solutions still return zero results or 0%, except `minimals`.
- PC searches include the locked piece on the first Fumen page. They use **Jstris 180** rotations and kicks like `sfinder-man`; standalone SFinder defaults to SRS with 90° turns only.
- Pattern syntax supports `*p7`, `[JSZO]!`, `[LJISZ]p4`, `[^TIL]!`, comma-joined stages, and semicolon-separated branches (`TI,[JOS]!,*p2;TO,[IJS]!,*p2`).
- A newline (LF, CR or CRLF) works like `;`: `TI` and `OT` on separate lines mean `TI;OT`, not `TIOT`. Empty branches are ignored. Nonempty branches must have equal length. Counts include duplicate queues across branches. SFinder `percent` truncates queues to the required length and removes duplicates, so denominators and percentages can differ.
- Single-queue commands (`solve-one`, `solve-all`, `per-save-all`) require a concrete queue, not pattern syntax.

## Path (`path`)

Enumerates every distinct PC solution reachable by at least one case in the pattern and encodes them as Fumen pages:

- Ordered by **coverage descending**, then canonical solution key ascending.
- Placements that cover the same cells with the same piece types count as one solution. SFinder can count different placement histories separately, so totals may differ slightly.
- Each page comment has the form `32.86% (1656/5040)` over all concrete cases.
- Returns `fumen: null` when no case is solvable.

## Chance (`chance`)

Checks whether each queue has at least one PC solution and returns `total`, `success`, `failed`, `failedQueues`, and `percent`. `outputMode: 'count'` omits `failedQueues` and evaluates large patterns via weighted prefixes. Empty valid patterns return zeros.

## Saves (`saves`)

Collects **all exact save outcomes for each queue** (preserving duplicate pieces) and evaluates expressions against that outcome set:

```text
T       at least one outcome contains T
TI      one exact outcome contains both T and I
T||I    T or I is saveable
T&&I    T is saveable and I is saveable (possibly via different outcomes)
^T      at least one outcome avoids T
!T      no outcome contains T
TT      one outcome contains two T pieces
/TT/    regex against exact save strings
```

- Thus `TI != T&&I` and `^T != !T` in `saves`.
- Omitted `wantedSave`, `""`, or `"ALL"` returns all exact outcomes in `saveResults`.
- A comma-separated string or array evaluates multiple expressions in one shared pass and returns `wantedSaveResults`.
- `expression#alias` attaches display metadata; characters after `#` up to the next `,` are treated as alias text, so `/` inside an alias (e.g. `T#T/I,I`) is safe.

## Minimals (`minimals`)

By default, finds the exact smallest number `minimalCount` (K) of solutions covering all cases that satisfy the PC/save filter.

- If none qualify, `Error` starts with `no minimal:`. `no PC solutions found` means the board and pattern had no solution; `no PC solutions matched wantedSave` means the filter removed every solution.
- Omitted `wantedSave`, `""`, and `"ALL"` mean no save filter (fixed queues without a final bag are allowed).
- Unlike `saves`, `minimals` evaluates **each concrete solution's own exact saved multiset** (`^X == !X`, `XY == X&&Y`), while still preserving multiplicity (`T`, `TT`, `/TT/`).

### Cover size and placement quality

`sizeSolver` chooses how to prove K: `'auto'` (default), `'rust'`, `'highs'` or `'cpsat'`. Auto starts in Rust. If the estimated search is too large or Rust visits 8,000 nodes without proving K, CP-SAT proves it from the same reduced matrix. Auto uses HiGHS instead when CP-SAT is unavailable. Explicit `'rust'` continues the exact search without a handoff. This can take a long time.

At that size, `quality: 'bounded'` attempts a quality proof within a budget and refines the cover if needed. Use `'optimal'` when you need a proof, or `'refine'` for local improvement. `qualityProven` tells you whether the cover's placement quality was proved optimal. For example, `{quality: 'optimal', qualitySolver: 'rust'}` requests a Rust-only quality proof without changing how K is found. See the [options and diagnostics](docs/API_REFERENCE.md#minimals).

**Placement quality** rates how easy a solution is to play, from 4 (easiest) to 1 (hardest). A solution is harder if its easiest placement order leaves more empty cells covered from above, or if more of its pieces are split by an already cleared row. Soft drops, tucks and spins do not make it harder. See the [exact definition](docs/API_REFERENCE.md#placement-quality).

On 5–6-line boards with many solutions, proving K for `minimals` or `per-save-minimals` can take several minutes or more. Even when K is proved quickly, `'optimal'` can take more than 15 minutes if dozens of solutions still need to be chosen from hundreds of candidates. Use `'bounded'` or `'refine'` to limit time spent on quality. Pass an `AbortSignal` as `signal` in the Worker request options to allow cancellation.

### Accepting a cover before the minimum is proved

For `minimals` with `sizeSolver: 'auto'` and `quality: 'bounded'` or `'refine'`, add `sizeTimeLimitMs: 30000` to give the size solver 30 seconds. The budget starts at matrix reduction. Enumeration and quality are separate, and the initial Rust search can run past the limit. CP-SAT uses any remaining time. A faster machine may finish the proof within the same budget. A longer limit on a large problem can increase memory use by letting CP-SAT run.

With this option, `coverCount` tells you how many solutions you received. They cover every successful case. If `sizeProven` is true, `minimalCount` and `sizeLowerBound` both equal `coverCount`. Otherwise `minimalCount` is `null`, the minimum lies between `sizeLowerBound` and `coverCount`, and only local refinement runs (`qualityProven: false`).

## Per-save minimals (`per-save-minimals`)

If the field needs `P` pieces to complete the PC, every expanded queue must have length `P + 1`:

```text
remainingCells      = clear * 10 - occupiedCells
piecesNeeded        = remainingCells / 4
expectedQueueLength = piecesNeeded + 1
```

- A single queue can be solved directly in bounded mode or with the automatic or Rust optimal solver when `sizeSolver` is automatic.
- Pattern inputs share enumeration. For optimal proofs `qualityWorkers` limits workers shared by Rust and CP-SAT: `'auto'` uses half the logical cores (rounded down, 1–4); `1`–`4` adds a cap; `0` processes saves one at a time.
- Automatic optimal proofs run one engine at a time for each piece. Equally optimal solutions may differ between runs.
- For a single queue, `results[piece].placementQuality` is the placement quality (1–4) of the selected solution. It is `null` without a solution or with several queues.
- Each piece's diagnostics live under `results[piece].diagnostics`.

## Exact single-queue solver

- `solve-one` (length `P`): picks the solution with the lowest [difficulty](docs/API_REFERENCE.md#placement-quality), then the most playable piece orders, then the first canonical key. `placementQuality` is its placement quality (1–4), or 0 when unsolved.
- `solve-all` (length `P`): returns every distinct PC solution.
- `per-save-all` (length `P + 1`): groups every solution by the one saved piece.

## Cover, Cover-percent, and Congruent

- **`cover` (`Jstris 180`):** checks whether the pieces can lock in a playable order. All supported 2–6-line targets fit at most 15 pieces and use `batch_wasm.wasm`. On a single page, every colored cell belongs to a target piece, as in `ezcover`. Mark an existing stack in gray (`X`) or supply a continuous placement history (`spin --split yes`). T-spin modes (`any`/`tsm`, `tss`, `tsd`, `tst`) follow `solution-finder 1.42` minimum-line thresholds.
- **`cover-percent`:** evaluates each page as a drawing, ranks by PC solve rate on the bottom `clear` rows, and deduplicates identical drawings. Both `queues` and `count` modes allow filled drawings, support valid queues longer than 21 pieces and preserve repeated queue weights. A drawing's cover rate counts every queue that can build it, whichever way its colors split into pieces, so it can exceed `ezcoverpercent`.
- **`congruent` (`TETRIO 180`):** treats colored cells as the fill region (`blueGarbage: true` includes gray/X cells). It searches each page independently and combines the results. A drawing whose colors can split into pieces in several ways is one solution. Identical solutions on different pages count separately toward `maxSolutions`.
- **`congruent-cover`:** generates congruent alternatives and then runs Jstris-180 queue coverage (`outputMode`: `'variants'`, `'coverage'`, `'count'`). Each playable split is a separate entry in `targets`.
- `congruent` and `congruent-cover` search only pages whose fill count is divisible by four and whose pattern supplies at least `fill / 4` pieces. Zero fill is valid. If no page meets both conditions, the request throws `RangeError`.

## SFinder options and outputs not supported here

- `cover`: `--drop`, `--starting-b2b`, `--last-sd`, `--max-softdrop`, `--max-clearline`, `--priority` and the `AND` intersection across all targets.
- `percent` (called `chance` here) and `path`: `--page` and `--drop hard`. `path` also lacks `--reserved yes`; colored cells are occupied from the start.

## Further reference

- [README.md](README.md)
- [docs/API_REFERENCE.md](docs/API_REFERENCE.md)
- [docs/SAVE_EXPRESSIONS.md](docs/SAVE_EXPRESSIONS.md)
- [docs/PER_SAVE_MINIMALS.md](docs/PER_SAVE_MINIMALS.md)
- [docs/SINGLE_QUEUE_SOLVER.md](docs/SINGLE_QUEUE_SOLVER.md)
- [docs/BATCH_ENGINE.md](docs/BATCH_ENGINE.md)
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
