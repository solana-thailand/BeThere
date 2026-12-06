#!/usr/bin/env bash
# Build the escrow (read-only, unchanged) and the turnout program to SBF,
# then run the turnout tests against both .so files. Always rebuilds: the
# tests load the .so, so a stale binary would test old code.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cargo/target-turnout}"
# Agent shells pin RUSTUP_TOOLCHAIN, which outranks rust-toolchain files.
unset RUSTUP_TOOLCHAIN
(cd "$here/../bethere-escrow" && quasar build >/dev/null)
(cd "$here" && quasar build >/dev/null)
cd "$here"
cargo test --locked "$@"
