# Fumen processing

Fumen input and output use a [bundled ES module copy](../src/vendor/tetris-fumen/index.mjs)
of `tetris-fumen` 1.1.3. It reads encoded values with a cursor instead of
shifting the remaining array and initializes empty fields with a single array
fill. See [third-party notices](../THIRD_PARTY_NOTICES.md) for the source and license.

The decoder reads the complete source, including trailing pages. For Batch coverage,
`mirror: true` includes mirrored targets; Fumen page flags are decoded separately.

## Request-local input reuse

`Page.field` copies the field. Board and batch scans read that getter once per
scan. PC validation reads one field snapshot and obtains the highest occupied
row and target bitboard in one traversal; each row is accumulated as a 10-bit
number before conversion to BigInt.

Minimals and per-save-minimals wrappers pass their validated board/page
to the calculation helpers as an optional second argument. Single-queue output
reuses the page returned by `pcGeometry`. These feature entry points decode the
source once per request. Existing standalone helper calls remain supported.
There is no global decoded-page cache or change to `Page.field` itself.

`combineWithIntro` optionally receives the already decoded source page. It builds
an intro with the requested title and copied flags instead of mutating the
caller's page. Decoded fields remain independent; the public encoder handles
operations, quiz comments, lock, mirror, rise and colorization as before.

## Output field construction

`solutionPage` extracts 10-bit numeric rows from the board and seven masks,
then fills a public, independently mutable `Field`. It avoids the intermediate
tiling string and its reparsing, and replaces per-cell BigInt tests with numeric
bit tests. Overlapping masks retain the first matching `IJLOSTZ` color priority;
piece colors still override the initial-board gray cells.

The standard encoder still performs its own field conversion and Fumen encoding.
This change does not add a custom codec or access private library fields.
