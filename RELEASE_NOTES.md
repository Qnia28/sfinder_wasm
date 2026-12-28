# sfinder-wasm 4.2.1

- **Easier solutions:** `minimals`, `per-save-minimals` and `solve-one` now prefer solutions that are easier to play, instead of those with the most playable piece orders. A solution is harder if its easiest placement order leaves more empty cells covered from above, or if more of its pieces are split by an already cleared row. Soft drops, tucks and spins do not make it harder. The minimum K and the covered queues are unchanged. See [placement quality](https://github.com/Qnia28/sfinder_wasm/blob/v4.2.1/docs/API_REFERENCE.md#placement-quality).
- **Faster quality proofs:** Quality now has four levels, which leaves less to prove. Across 851 `minimals` requests in CI, `quality: 'optimal'` took 340 seconds in total instead of 727, with 7 requests over 30 seconds instead of 13. The default `'bounded'` was 9% faster and proved the best quality for 756 requests instead of 697. These are whole-request times, with requests over 30 seconds counted as 30. Solution enumeration alone was 2% slower.
- **Renamed result field:** `playableOrderCount` is now `placementQuality` in `solve-one` and `per-save-minimals`.

Download **`sfinder-wasm-4.2.1.zip`** for the ready-to-use distribution. Verify it against `SHA256SUMS.txt`; `FILES.json` lists the size and SHA-256 of each file inside. Keep the license notices and supplied third-party sources when redistributing.

## Migrating from 4.2.0 to 4.2.1

Upgrading from 4.1.x? Read the [4.2.0 migration notes](https://github.com/Qnia28/sfinder_wasm/blob/v4.2.0/RELEASE_NOTES.md#migrating-from-410-to-420) first.

- **Read `placementQuality` instead of `playableOrderCount`.** It ranges from 4 (easiest) to 1 (hardest) and is no longer a count. As before, `solve-one` returns 0 when unsolved, and `per-save-minimals` returns `null` for pieces without a solution and for patterns with several queues.
- **Expect different solutions.** Saved Fumens and keys from `minimals`, `per-save-minimals` and `solve-one` can differ from 4.2.0.
- **Direct JS calls:** in PC results, `qualityVector` and the `qualities` array from pattern enumeration now hold values from 1 to 4. Covers solved with your own `qualityFor` are unaffected. Enumerated solutions add `quality`; `orderCount` is unchanged.
