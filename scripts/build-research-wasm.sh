#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../rust"
source ../scripts/wasm-path-flags.sh

# Separate builds keep Cargo from enabling pc-core's PC-only overrides in Batch.
for engine in pc-wasm batch-wasm; do
  cargo build -p "$engine" --features "$engine/research" \
    --release --target wasm32-unknown-unknown --target-dir target/research-wasm --locked --offline
done
mkdir -p ../tools/research-wasm
cp target/research-wasm/wasm32-unknown-unknown/release/pc_wasm.wasm ../tools/research-wasm/
cp target/research-wasm/wasm32-unknown-unknown/release/batch_wasm.wasm ../tools/research-wasm/
