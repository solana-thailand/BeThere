#!/usr/bin/env bash
# Build bethere-turnout for SBPF v3, fetch the escrow binary deployed on
# devnet, then run the host tests and the SVM tests against both .so files.
# Always rebuilds: the SVM tests load the .so, so a stale binary would test
# old code.
#
# Needs Agave >= 4.4 (cargo-build-sbf with platform-tools that target v3).
# Extra args go to the SVM `cargo test` (e.g. --test resolve_guards).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
# Agave shells and agent shells pin RUSTUP_TOOLCHAIN; it outranks toolchain files.
unset RUSTUP_TOOLCHAIN

prog_target="${TURNOUT_TARGET_DIR:-$HOME/.cargo/target-turnout-v3}"
svm_target="${TURNOUT_SVM_TARGET_DIR:-$HOME/.cargo/target-turnout-svm}"
out="$prog_target/deploy"
cache="$HOME/.cache/bethere-turnout"
escrow_id="C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T"
mkdir -p "$out" "$cache"

# 1. The program, as deployed: SBPF v3.
(cd "$here" && CARGO_TARGET_DIR="$prog_target" cargo-build-sbf --arch v3 --sbf-out-dir "$out" >/dev/null)
python3 - "$out/bethere_turnout.so" <<'PY'
import sys
d = open(sys.argv[1], "rb").read()
v = int.from_bytes(d[48:52], "little")
sys.exit(0) if v == 3 else sys.exit(f"{sys.argv[1]}: SBPF v{v}, expected v3")
PY

# 2. The escrow the market reads: the bytes on devnet, fetched once (read-only).
escrow_so="$cache/bethere_escrow.devnet.so"
if [ ! -s "$escrow_so" ]; then
  solana program dump "$escrow_id" "$escrow_so" -u devnet >/dev/null
fi
echo "escrow (devnet dump) sha256 $(shasum -a 256 "$escrow_so" | cut -c1-16)"
echo "turnout (v3 build)   sha256 $(shasum -a 256 "$out/bethere_turnout.so" | cut -c1-16)"

# 3. Host tests of the program crate (pure arithmetic).
(cd "$here" && CARGO_TARGET_DIR="$prog_target" cargo test --locked --quiet)

# 4. SVM tests: both programs loaded, driven by instructions.
cd "$here/svm-tests"
TURNOUT_SO="$out/bethere_turnout.so" ESCROW_SO="$escrow_so" \
  CARGO_TARGET_DIR="$svm_target" cargo test --locked "$@"
