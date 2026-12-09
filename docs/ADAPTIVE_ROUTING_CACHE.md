# Existence routing and placement retention

Existence requests deduplicate identical queue strings before dispatch and remap
the Boolean results to every original case. Duplicate cases keep their original
order and multiplicity. Full enumeration, path and minimum-cover routing retain
their separate profiles. A `path` result identifies its route with `enumerationBackend`.

For heights 5–6, requests with 64–255 unique queues can use a bounded scalar
probe before selecting a backend. Up to 16 stratified queues, with a fixed seed,
are tested with at most 256 DFS nodes each. Exhaustion returns unknown, never
false, and stops further probing. Completed results are reused in the final
output. Unknown queues are solved exactly by the selected backend. Placement
entries created during probing remain valid; partial dead-state memo tables are
discarded. The node budget bounds DFS work, not wall-clock time or every lock
generation operation.

The selector uses the scalar probe's node count and the average number of queues
per piece multiset (a measure of geometry sharing). With the pattern backend
available, heights 5–6 use it directly from 256 unique queues. Heights up to
4 switch at 2,048 unique queues without probing. These thresholds select how to
check PC existence; [Minimals quality routing](API_REFERENCE.md#minimals)
applies later to a cover problem with a proven minimum size.

The placement cache no longer clears all entries above 32,768 entries. Each
entry records its last request epoch. At request boundaries, an estimated byte
budget triggers retention of recently used entries up to 75% of the budget.
The default is 8 MiB. Payload estimates include placement arrays plus conservative
per-entry bookkeeping; they are not measurements of total WASM memory, hash-table
capacity or allocator overhead. Large individual searches can temporarily exceed
the retention budget. This policy also runs between queues in a scalar batch, so
it can reduce repeated work inside a single public request.

Advanced callers can use `solver.setPlacementCacheBudget(bytes)` (1 KiB–256 MiB).
`solver.stats()` adds `cacheEstimatedBytes` and `cacheEvictions`. Legal-pack or
pruning-rule changes continue to invalidate both cached placements and byte
accounting. Each solver has a cache for its own height; the 64-bit key packs
the board into bits 0–59 and the piece into bits 60–62 for all supported heights.
No queue-dependent dead memo or cross-request minimum-cover result cache is added.

Deploy the matching PC WASM and JavaScript files together. The 4.0 wrappers
use `solver_release_scratch` after copying results. Browser memory tuning should
be measured on the target device because the budget concerns retained placement
payload, not the overall browser/Worker memory ceiling.
