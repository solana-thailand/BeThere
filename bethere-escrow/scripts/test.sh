#!/usr/bin/env bash
# Build bethere-escrow as SBPF v3 and run its SVM tests against that .so.
#
# Since Agave 4.5 a new deploy must be SBPF v3 (.issues/197), which needs
# Agave >= 4.4 (platform-tools that target v3). The tests live in svm-tests/
# (own workspace): the quasar-svm that loads v3 cannot share a dependency
# graph with this Quasar (.plans/053). `quasar build` still runs first: it
# generates the client crate the tests use (target/client/rust/...).
# Extra args go to the SVM `cargo test`.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
unset RUSTUP_TOOLCHAIN  # agent shells pin it; it outranks toolchain files

prog_target="${ESCROW_TARGET_DIR:-$HOME/.cargo/target-escrow-v3}"
svm_target="${ESCROW_SVM_TARGET_DIR:-$HOME/.cargo/target-escrow-svm}"
out="$prog_target/deploy-v3"
mkdir -p "$out"

(cd "$here" && CARGO_TARGET_DIR="$prog_target" quasar build >/dev/null)   # client crate
(cd "$here" && CARGO_TARGET_DIR="$prog_target" cargo test --locked --lib --quiet)   # src/seeds_golden.rs
(cd "$here" && CARGO_TARGET_DIR="$prog_target" cargo-build-sbf --arch v3 --sbf-out-dir "$out" >/dev/null)
python3 - "$out/bethere_escrow.so" <<'PY'
import sys
d = open(sys.argv[1], "rb").read()
v = int.from_bytes(d[48:52], "little")
sys.exit(0) if v == 3 else sys.exit(f"{sys.argv[1]}: SBPF v{v}, expected v3")
PY
echo "escrow (v3 build) sha256 $(shasum -a 256 "$out/bethere_escrow.so" | cut -c1-16)"

cd "$here/svm-tests"
ESCROW_SO="$out/bethere_escrow.so" CARGO_TARGET_DIR="$svm_target" cargo test --locked "$@"
