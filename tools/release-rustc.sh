#!/usr/bin/env bash
# A wrapper preserves target-specific linker flags and keeps absolute paths
# out of Cargo's flags fingerprint (which appears in generated paths).
set -eu
exec "$@" \
  --remap-path-prefix="$MCRS_ROOT=/mcrs" \
  --remap-path-prefix="${CARGO_HOME:-$HOME/.cargo}=/cargo" \
  --remap-path-prefix="${RUSTUP_HOME:-$HOME/.rustup}=/rustup"
