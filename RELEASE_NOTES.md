# sfinder-wasm 4.0.0

4.0 changes the public API. Minimals and Per-save Minimals still cover every successful queue with the minimum number of placements.

**What's new**

- Optimal quality proofs (`quality: 'optimal'`) finish faster on heavy setups.
- Worker requests can report progress through an `onProgress` callback in the request options.
- Long CP-SAT proofs on slower devices are less likely to trigger an unnecessary Rust recovery while they are still making progress.
- The PC worker rejects renamed and removed 3.3.1 options. Its error names the replacement when there is one.

**Upgrading from 3.3.1**

- Deploy the client and Worker files together; the Worker message format is now v2. Create clients with `createPcWorkerClient()` and `createBatchWorkerClient()`; `request(kind, input, options)` is unchanged. If you post messages directly, see the [v2 message format](https://github.com/Qnia28/sfinder_wasm/blob/v4.0.0/docs/API_REFERENCE.md#worker-protocol-v2).
- Use `clear` instead of `targetLines`.
- Batch kinds are `cover-percent` and `congruent-cover`, and `mirror` takes `true` or `false`.
- Minimals and Per-save Minimals options:

| 3.3.1 | 4.0 |
|---|---|
| `primary` | `sizeSolver` (`'ortools'` is now `'cpsat'`) |
| `secondary: 'auto'` / `'quality'` / `'2x2'` | `quality: 'bounded'` / `'optimal'` / `'refine'` |
| `secondary: 'nocpsat'` / `'integrated'` / `'threshold'` / `'cpsat'` | `quality: 'optimal'` with `qualitySolver: 'rust'` / `'integrated'` / `'threshold'` / `'cpsat'` |
| `exactHumanQuality` | `quality` |
| `secondaryWorkers`, `filterWorkers` | `qualityWorkers` |
| `fastStateBudget`, `fastPreviewBudget`, `fastGraceBudget`, `fastPolicy`, `secondaryTriage`, `secondaryProbeBudget` | fields of `qualityTuning` |
| `fastDiagnostics`, `secondaryDiagnostics` | `telemetry` |

- Removed options: `useHiGHS`, `singleSaveMask`, `outcomeCache`, `primaryProof`, `secondaryCpDelayMs`, `candidateLimit`.
- Result fields: `humanQualityExact` is `qualityProven`, `saveSuccess` is `success`, `analysisPattern` is `pattern`, `pathPattern` is `normalizedPattern`, Batch `count` is `solutionCount`, `coverTargets` is `targets`. Minimals `diagnostics` is grouped into `size`, `quality` and `telemetry`.
- Progress phases are `ready`, `enumerate`, `cover-size`, `quality-probe`, `quality-solve`, `solve` and `encode`.
- Module paths changed and `src/features.mjs` / `src/batch-features.mjs` are removed; see the [API reference](https://github.com/Qnia28/sfinder_wasm/blob/v4.0.0/docs/API_REFERENCE.md). Direct PC WASM callers should read the [PC ABI changes](https://github.com/Qnia28/sfinder_wasm/blob/v4.0.0/docs/API_REFERENCE.md#low-level-pc-wasm-changes).

Download **`sfinder-wasm-4.0.zip`** for the ready-to-use distribution. Verify it against `SHA256SUMS.txt`; `FILES.json` lists the size and SHA-256 of each file inside. Keep the license notices and supplied third-party sources when redistributing.
