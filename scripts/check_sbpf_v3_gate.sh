#!/usr/bin/env bash
# Can an SBPF v0 program still be deployed or upgraded? (SIMD-0500)
#
# The escrow is SBPF v0 (`.issues/123`). SIMD-0500 makes the upgradeable
# loader refuse any new deploy, upgrade or finalize of a v0/v1/v2 program.
# Programs already deployed keep executing; only the next deploy is blocked.
#
# This script used to watch BUwGLeF3… ("enable SBPFv3", SIMD-0178/0179/0189).
# That key went stale: Agave 3.1.10 kept listing it as "inactive" while devnet
# was already refusing v0 deploys, and Agave 4.4.2 does not know it at all
# (`.issues/197`). It now watches the SIMD-0500 key itself.
#
# The CLI only reports features it knows. An old CLI says "Unknown feature"
# here, and that must never read as "still open". So the script asks each
# installed CLI (SOLANA_BIN, PATH, then ~/.local/share/solana releases, newest
# first) and uses the first that knows the key; none does → exit 1.
#
# Exit codes: 0 every cluster still takes v0 · 10 a cluster refuses v0, or will
# at a scheduled epoch (`.issues/123` is live work) · 1 could not tell.
#
#   bash scripts/check_sbpf_v3_gate.sh             # read the clusters
#   bash scripts/check_sbpf_v3_gate.sh --self-test # prove each branch fires

set -euo pipefail

# SIMD-0500 — "Disable deployment of SBPF v0, v1 and v2 programs".
GATE="B8JJXCy5amZyWG9r7EnUYLwzXSXTxG7GZ1qZ1qggo83g"

# One `solana feature status <key>` output in, one word out:
# refuses | scheduled | accepts | unknown_key | unreadable.
classify() {
    local out="$1" line state
    if printf '%s' "$out" | grep -qF "Unknown feature"; then
        echo unknown_key
        return
    fi
    line=$(printf '%s\n' "$out" | grep -F "$GATE" || true)
    state=$(printf '%s' "$line" | cut -d'|' -f2 | xargs)
    case "$state" in
        "active since epoch "*) echo refuses ;;
        "pending until epoch "*) echo scheduled ;;
        inactive) echo accepts ;;
        *) echo unreadable ;;
    esac
}

# The epoch text from the status column ("active since epoch 1224" → that).
status_text() {
    printf '%s\n' "$1" | grep -F "$GATE" | cut -d'|' -f2 | xargs
}

SELF_TEST_FAILS=0
expect() {
    local want="$1" out="$2" got
    got=$(classify "$out")
    if [ "$got" = "$want" ]; then
        echo "ok    $want"
    else
        echo "FAIL  want $want, got $got"
        SELF_TEST_FAILS=$((SELF_TEST_FAILS + 1))
    fi
}

# Fixtures are real Agave 4.4.2 output shapes (read 2026-12-10/11), plus the
# two ways a read goes wrong. The old key must not satisfy the new gate.
self_test() {
    local head="Feature | Status | Activation Slot | Description"
    local desc="SIMD-0500: Disable deployment of SBPF v0, v1 and v2 programs"
    local nl=$'\n'
    expect refuses "$head$nl$GATE | active since epoch 1224 | 528768000 | $desc"
    expect scheduled "$head$nl$GATE | pending until epoch 1111 | NA | $desc"
    expect accepts "$head$nl$GATE | inactive | NA | $desc"
    expect unknown_key "Error: Bad parameter: Unknown feature: $GATE"
    expect unreadable "Error: RPC request error: connection refused"
    expect unreadable "$head${nl}BUwGLeF3Lxyfv1J1wY8biFHBB2hrk2QhbNftQf3VV3cC | inactive | NA | old v3 key"
    expect unreadable ""
    [ "$SELF_TEST_FAILS" -eq 0 ] || { echo "self-test: $SELF_TEST_FAILS failed"; exit 1; }
    echo "self-test: all branches fire"
}

if [ "${1:-}" = "--self-test" ]; then
    self_test
    exit 0
fi

# Pick a CLI that knows the key: SOLANA_BIN if set, else the one on PATH, else
# the newest installed Agave release that does. Asking each one (not comparing
# version strings) keeps this right if the key moves again. Only "Unknown
# feature" disqualifies a CLI; a network error is reported per cluster below.
pick_cli() {
    local c
    {
        [ -n "${SOLANA_BIN:-}" ] && printf '%s\n' "$SOLANA_BIN"
        command -v solana 2>/dev/null || true
        printf '%s\n' "$HOME"/.local/share/solana/install/releases/*/solana-release/bin/solana | sort -rV
    } | while IFS= read -r c; do
        [ -x "$c" ] || continue
        if [ "$(classify "$("$c" feature status "$GATE" -u d 2>&1 || true)")" != unknown_key ]; then
            printf '%s\n' "$c"
            break
        fi
    done
}

picked=$(pick_cli)
if [ -z "$picked" ]; then
    echo "No installed solana CLI knows SIMD-0500 ($GATE)." >&2
    echo "Install Agave >= 4.4 (agave-install init 4.4.2), or set SOLANA_BIN." >&2
    exit 1
fi
SOLANA="$picked"
echo "CLI: $("$SOLANA" --version 2>/dev/null || echo unknown)  ($SOLANA)"

status=0
for cluster in m d t; do
    case "$cluster" in
        m) label="mainnet" ;;
        d) label="devnet" ;;
        t) label="testnet" ;;
        *) label="$cluster" ;;
    esac

    out=$("$SOLANA" feature status "$GATE" -u "$cluster" 2>&1 || true)
    case "$(classify "$out")" in
        refuses)
            echo "$label: REFUSES v0/v1/v2 deploys and upgrades ($(status_text "$out"))."
            echo "        A v0 escrow cannot be deployed or upgraded here; it needs an"
            echo "        SBPF v3 build (.issues/123, .plans/053)."
            [ "$status" -eq 1 ] || status=10
            ;;
        scheduled)
            echo "$label: will refuse v0/v1/v2 deploys ($(status_text "$out"))."
            echo "        Build v3 before deploying here (.issues/123, .plans/053)."
            [ "$status" -eq 1 ] || status=10
            ;;
        accepts)
            echo "$label: still accepts v0 deploys (SIMD-0500 inactive)"
            ;;
        unknown_key)
            echo "$label: THIS CLI DOES NOT KNOW SIMD-0500 ($GATE)."
            echo "        Not 'still open': use Agave >= 4.4 (or set SOLANA_BIN)."
            status=1
            ;;
        *)
            echo "$label: could not read the gate:"
            printf '%s\n' "$out" | sed 's/^/        /'
            status=1
            ;;
    esac
done

exit "$status"
