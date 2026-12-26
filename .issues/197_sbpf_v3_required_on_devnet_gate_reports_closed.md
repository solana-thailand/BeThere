# 197 — Devnet now refuses new SBPF v0 deploys, while the SBPF gate still says "closed"

**Status:** fixed on develop. The gate fix (watch SIMD-0500 `B8JJXCy5…`,
fail loud when the CLI cannot know the key; see "Gate fix" below) merged to
develop with `feature/escrow-sbpf-v3` (PR 397, 2026-12-26), and the devnet
escrow `C6HDeZES…` was upgraded in place to the v3 build the same day —
sig `3oNPpgQ9…`, slot 537284170, dump byte-for-byte (plan 053;
`.issues/123`). The merged script's `--self-test` fires all branches
(2026-12-26). A fresh read the same day: SIMD-0500 is active on all three
clusters, mainnet having joined at epoch 1111. The 2026-12-06 finding below
is historical: the block it described is gone — the live escrow is v3 and
new deploys work again (as v3).
**Found:** 2026-12-06, deploying the hackathon turnout program
(`.plans/052`, branch `feature/turnout-market`).
**Severity:** medium. No money at risk; the next escrow fix cannot ship to
devnet until the escrow builds as v3.

## What happened (2026-12-06, read from the clusters)

- `solana cluster-version` reports **4.5.0-rc.1** for devnet, testnet and
  mainnet-beta RPC nodes. The local toolchain was Agave 3.1.10.
- The same program, deployed to devnet with `solana program deploy`:

  | Build | Result |
  |---|---|
  | SBPF v0 (Quasar default, platform-tools v1.52) | refused on chain: "Detected sbpf_version required by the executable which are not enabled" |
  | SBPF v1 (`--arch v1`) | refused on chain, same message |
  | SBPF v2 (`--arch v2`) | refused by the CLI verifier before upload ("unknown eBPF opcode 0x18", `lddw`) |
  | SBPF v3 (Agave 4.4.2, platform-tools v1.57, `--arch v3`) | **deployed** (`6VXUr9y3…`, slot 530118899) |

- At the same time `bash scripts/check_sbpf_v3_gate.sh` printed
  "closed (SBPFv3 deployment still disabled)" for all three clusters and
  exited 0. It greps `solana feature status` for the key
  `BUwGLeF3Lxyfv1J1wY8biFHBB2hrk2QhbNftQf3VV3cC`, and the 3.1.10 CLI only
  lists feature keys it knows. A newer runtime gating deploys on keys the
  old CLI does not know reads as "still closed": the false-calm shape the
  script's own header warns about.
- Only the devnet refusal was observed. Mainnet was not tried (we do not
  deploy there); its RPC node reports the same version.

## Impact on BeThere

1. **The escrow cannot be upgraded on devnet** until it is rebuilt as v3.
   Its pinned Quasar (`3d6fb0d`) does not link for v3 (`undefined symbol:
   abort` from the panic handler). Quasar `b0de7db` does; the turnout
   program uses it.
2. **The escrow source does not build on Agave 4.4.2** (the machine's
   active release since 2026-12-06). CI is unaffected: `escrow-tests` pins
   3.1.10. Locally: `agave-install init 3.1.10` to build the escrow.
3. Moving the escrow to Quasar `b0de7db` is not a version bump only. What
   the turnout move needed: `cpi::Seed` import path; remaining accounts
   arrive as `RemainingAccount` (read through
   `as_account_view_unchecked()`); `zeropod` pinned to Quasar's lock (a
   newer one pulls a second `wincode`); and **Quasar now resolves a repeated
   remaining account instead of rejecting it** (the old rev returned
   `RemainingAccountDuplicate`, 3016). The escrow reads remaining accounts in
   `close_event.rs` and `introspection.rs`; any duplicate protection they
   got from the framework must be re-checked before the move.
4. A v3 build cannot be loaded by quasar-svm `cf3c06a` (the escrow's test
   harness); `b5a9363` can, but it cannot share a dependency graph with
   Quasar `b0de7db` (solana-address `>= 2.6` vs `< 2.6`). The turnout
   program solved this with a separate test crate (`bethere-turnout/svm-tests/`)
   that loads the built `.so`.

## Next steps

1. **Fix the gate** so it cannot report "closed" blind: print
   `solana cluster-version` next to the CLI version and exit 1 ("could not
   tell") when the cluster's major version is newer than the CLI's. The
   real answer is a deploy probe; record the procedure here (a tiny v0
   program to a throwaway keypair on devnet, then
   `solana program close --buffers` to get the SOL back).
2. **Plan the escrow v3 rebuild** under `.issues/123`, using the turnout
   branch as the worked example (toolchain, Quasar API changes, separate SVM
   test crate, reproducible build: the turnout v3 build was byte-identical
   on rebuild, sha256 `10350d018edbd7f4…`). Audit the duplicate-account
   change in point 3 first.
3. Update `.issues/123`'s Status to point here.

## Gate fix (2026-12-11)

The deploy-blocking feature is SIMD-0500 itself,
`B8JJXCy5amZyWG9r7EnUYLwzXSXTxG7GZ1qZ1qggo83g` ("Disable deployment of SBPF
v0, v1 and v2 programs"). Read with Agave 4.4.2 on 2026-12-11:

| cluster | SIMD-0500 |
|---|---|
| devnet | active since epoch 1224 (slot 528768000) |
| testnet | active since epoch 1097 |
| mainnet | pending until epoch 1111 |

`BUwGLeF3…` is "Unknown feature" to 4.4.2 on every cluster, and 3.1.10 does
not know `B8JJXCy5…`, so no single key works across both CLIs. The script now
watches `B8JJXCy5…` and exits **1** on "Unknown feature", so running it with
the old CLI fails loudly instead of saying "closed". It picks its CLI by
asking: `SOLANA_BIN` if set, then the one on PATH, then the installed Agave
releases newest first, and uses the first that knows the key. So a plain
`bash scripts/check_sbpf_v3_gate.sh` works while 3.1.10 is the active release
(it is on PATH again for the escrow build): it found 4.4.2 and exited 10. With
no capable CLI it exits 1. `--self-test` covers all five outcomes (refuses, scheduled,
accepts, unknown key, unreadable output) plus the old key not counting as the
new one. Real runs: 3.1.10 → exit 1 on all three clusters; 4.4.2 → exit 10.

Step 1's `cluster-version` comparison was not built: reading the SIMD-0500
key directly answers the question it was a proxy for. The deploy probe stays
the ground truth if the key is ever renamed again.

## How to reproduce

```sh
solana cluster-version -u devnet                 # 4.5.0-rc.1 on 2026-12-06
bash scripts/check_sbpf_v3_gate.sh               # still says "closed"
# with Agave 3.1.10 active, any fresh keypair as payer (needs ~0.6 devnet SOL):
cd bethere-escrow && quasar build
solana program deploy <target>/deploy/bethere_escrow.so -u devnet \
  --program-id <new throwaway keypair>           # refused: sbpf_version not enabled
solana program close --buffers -u devnet         # reclaim the buffer
```
