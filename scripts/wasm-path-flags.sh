# Sourced from the Rust workspace. Cargo's encoded form also handles spaces in
# checkout paths, which a plain RUSTFLAGS string would split into two arguments.
rust_workspace=$(pwd -W 2>/dev/null || pwd -P)
if [[ ! -v CARGO_ENCODED_RUSTFLAGS ]]; then
  flags=${RUSTFLAGS:-}
  CARGO_ENCODED_RUSTFLAGS=${flags// /$'\x1f'}
fi
if [[ -n "$CARGO_ENCODED_RUSTFLAGS" ]]; then CARGO_ENCODED_RUSTFLAGS+=$'\x1f'; fi
export CARGO_ENCODED_RUSTFLAGS+="--remap-path-prefix=${rust_workspace}=."
