# Minimum-cover proof and quality optimization

`sizeSolver: 'highs'` proves the minimum cover size K with the standard integer
covering model. Both `minimals` and `per-save-minimals` accept this option.

## Usage

```js
const result = await runPcWorkerRequest({
  kind: 'minimals',
  input: {
    sourceFumen: 'v115@9gC8GeC8GeC8GeC8QeAgH',
    pattern: 'I,*!',
    wantedSave: 'ALL',
    clear: 4,
    useHold: true,
    sizeSolver: 'highs',
    quality: 'bounded',
  },
});
```

To prove the best quality at that K, use `quality: 'optimal'`. Its Rust
[state budgets](API_REFERENCE.md#minimals) govern handoff to CP-SAT;
the [CP-SAT quality model and retries](ARCHITECTURE.md#cp-sat-quality-proof)
apply after handoff.
