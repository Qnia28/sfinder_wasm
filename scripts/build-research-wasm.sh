#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../rust"
source ../scripts/wasm-path-flags.sh

cargo build -p pc-wasm -p batch-wasm --features pc-wasm/research,batch-wasm/research \
  --release --target wasm32-unknown-unknown --target-dir target/research-wasm --locked --offline
mkdir -p ../tools/research-wasm
cp target/research-wasm/wasm32-unknown-unknown/release/pc_wasm.wasm ../tools/research-wasm/
cp target/research-wasm/wasm32-unknown-unknown/release/batch_wasm.wasm ../tools/research-wasm/
