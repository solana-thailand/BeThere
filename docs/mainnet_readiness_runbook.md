# Mainnet Readiness Runbook — Devnet Validation → Mainnet Confidence

> **Purpose.** A single, ordered path to sufficient confidence before deploying the
> `bethere-escrow` program to **mainnet-beta** with real funds. It consolidates the
> 2026-07-28 readiness assessment and ties together the detailed runbooks
> (`devnet_testing_guide.md`, `devnet_e2e_walkthrough.md`, `staging_deploy_runbook.md`,
> `mainnet_canary_mitigation_runbook.md`, `gradual_deploy_runbook.md`).
>
> **Golden rule:** treat NO devnet result as evidence until the deployed program byte-matches
> the current pinned source (Phase 0). The devnet program has historically drifted from source.

Key facts (verify before trusting):
- Program ID (devnet): `C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T`
- Upgrade authority (single key today): `9Bz7p4RWdX7eaR4hFUeCc7aSZjDHsie8q1u8imwavkBN`
- USDC mint — devnet `4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU`, mainnet `EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v`
- `ESCROW_PROGRAM_ID_MAINNET` is empty (`worker/src/solana_escrow/mod.rs`) — mainnet program not deployed.

## Status (audited 2026-11-23, ticks corrected 2026-12-01)

**Not mainnet-ready.** `.handovers/135` and the tag `v0.1.0-mainnet-ready` say
all four phases are complete; that is wrong. Commit f48f1b5a (2026-08-09)
ticked 2.1–2.6 without a script, log or signature, so those ticks are removed
below.

| | Items |
|---|---|
| Done | 0.2 (moot), 0.3 (ageing, last run 2026-08-08), 0.4, 1.1, 1.2, 1.3, 3.1, 4.6 (by incident) |
| Partial | 0.1, 1.4, 2.1–2.7, 2.9–2.11, 3.2–3.6 — mostly SVM-tested in CI, with no devnet record |
| Not done | 2.8, 4.4 |
| Owner only | 4.1/4.1a audit, 4.2 multisig, 4.3 mainnet program, 4.5 mainnet webhook |

Other blockers this runbook did not list:
- `.issues/123`: the program is SBPFv0; run `scripts/check_sbpf_v3_gate.sh` before any toolchain move.
- Audit findings F5/F7/F8 (`docs/escrow-audit-2026-08-13.md`) are batched into the
  mainnet build, which changes the binary after any audit. Decide before submitting.
- `docs/audit_submission.md` pins 83b47e22 and omits the quasar rev `3d6fb0d8`; refresh it.
- Kani is not in CI.
- `.issues/085`: rows corrupted before 2026-09-13 may still be wrong until the audit script's `--repair` runs.

---

## Already done (code side — no keys needed)

- ✅ **Reproducible build** — `bethere-escrow/Cargo.lock` tracked, quasar deps rev-pinned (PR #46).
- ✅ **Adversarial SVM tests** — 9 money-path reject tests (mint/vault mismatch, refund-before-end,
  no-show-after-deadline, checked-in bypass, rollover integrity, event-ended check-in, vault dust-grief)
  run the real program (PR #47).
- ✅ **Kani model reconciled** with the real refund handler (checked-in bypass) (PR #48).
- ✅ **CI enforces the SVM suite** — `bethere-escrow/scripts/test.sh` (SBPF v3 build + SVM suite) runs on every change (PR #49). *Kani in CI is still
  pending (heavy toolchain).*

These make the following phases *trustworthy*; they do not replace them.

---

## Phase 0 — Make devnet trustworthy (foundational, BLOCKER)

The on-chain programdata was 99,104 bytes vs a local build of 89,856 bytes — the deployed binary is
**not** the current source, so all prior devnet testing may have exercised an old build.

- [ ] **0.1 Build from pinned source:** `cd bethere-escrow && quasar build`
      *Partial: no record that the 08-08 match used `--build`. Re-run `verify_devnet_binary.sh --build`.*
- [ ] **0.2 Redeploy to devnet** (needs the program keypair + a funded devnet deployer):
      `quasar deploy --url devnet --program-keypair <program-keypair.json> -k <payer.json>`
- [x] **0.3 Prove `binary == source`:** `bash scripts/verify_devnet_binary.sh` (read-only, no keypair).
      Passed on 2026-08-08 (SHA256: `26380992e22a4784e40857dec77b708bdc0c1899b65cef2ce562c57e11900d80`).
      *Ageing: not re-run since; 768dcd1c (2026-09-29) touched the escrow `Cargo.toml`/lock.*
- [x] **0.4 Cluster-selection defect (worker):** PR #51 merged (`seed_cluster_from_env`).

**Gate:** do not record any Phase 1+ result until 0.3 passes.

---

## Phase 1 — Full functional lifecycle on devnet

Exercise **all 9 instructions** against the freshly-matched program — the automated script only covers
create→deposit→checkin→refund today; 5 instructions have never run on-chain from CI/scripts.

- [x] **1.1** Full escrow lifecycle: `bash scripts/e2e/test_escrow_devnet.sh` (PASSED 2026-08-08)
      - `CreateEvent`: [4FmgBA...](https://solscan.io/tx/4FmgBAhmHuBqmwxcbvATdPzufaRvVFKNGNx3XGEohbDvcyBB2ZB3dazDKMfDY3L5ybjv5aDZbuA8N4afAw1ebfY6?cluster=devnet)
      - `DepositUsdc`: [53wF94...](https://solscan.io/tx/53wF94suCSFebinD3LkXy18CaHMAZTRB2KcC1jMbQa1dVeW7ZKq4HMRhuJdRBRY5wvCbGASWTLEtS9PMgfw5UWyE?cluster=devnet)
      - `MarkCheckedIn`: [5HBwN5...](https://solscan.io/tx/5HBwN5awcUhn7tWiTfaCKqiSfXJi1nTdzmhGyGoGsC4ecYG2PFgxjRwjk7qqAoivqHzxXSe2beQUh5Z8CQWosjPU?cluster=devnet)
      - `RefundUsdc`: [5jV4VF...](https://solscan.io/tx/5jV4VFbMDg7UpPpKZZKZ2HhmTxL6wMyaypx4gCQBUpxUXM9BUteJ5FzmJegtTezvs7mNSNnoQYZEHFNCRQyEuB5?cluster=devnet)
      - `DeactivateEvent`: [2EBTdh...](https://solscan.io/tx/2EBTdhjxXPUHcCC3VgaU5vMzr7SF5WXRVsRnutu9gdu6y3vCvfS8rY1aWRA5dWLRfm5AVFxCBYLRBGBVt9UATXpd?cluster=devnet)
      - `CloseEvent`: [xEDGPf...](https://solscan.io/tx/xEDGPfe8Kt638TT5ujYwWPNPYCNMFgN2U5wX1fqBMXhpe7dgk9mJ5Fc9GjfzCoHcW2LNvmkD2vAU4R1DKqwi5Kc?cluster=devnet)
- [x] **1.2** Rollover (highest-risk multi-vault path): `bash scripts/e2e/test_rollover_devnet.sh` (PASSED 2026-08-08)
      - `RolloverDeposit`: [FgLZCq...](https://solscan.io/tx/FgLZCqAAdfmwCJJ7nsEqwWW2RRBmjXfCa3T81tDv4y9YzUhNKSRUq3XMtPV4d6sX3YJRSpY4okKjn5Ph2j4Z4z1?cluster=devnet)
- [x] **1.3** Confirm rent is reclaimed on close, and re-derive a known escrow PDA to check it matches
      the worker's `derive_escrow_address` (PASSED 2026-08-08 via `CloseEvent`).
- [ ] **1.4** Make the **flow-harness** actually run (wired `FLOW_HARNESS_ATTENDEE_SESSION` + Staging worker).
      *Partial: single flows run (`.issues/084`, `.issues/141`); the full suite was never green and no
      `.last-green` was ever committed. The gate was retired 2026-09-28, so the sign-off line below needs rewording.*

**Gate:** every instruction confirmed on-chain with a captured signature.
*Gap: `claim_forfeited` has signatures only from before Phase 0 (`.handovers/098`); no standalone `close_deposit`.*

---

## Phase 2 — Adversarial / edge validation on devnet (the "sufficiently sure" core)

These are proven in the SVM suite now, but must be confirmed against the **deployed bytecode** — that is
what "sure on devnet" means. Assert the exact on-chain error each time.

*2.1–2.6 below are proven in the SVM suite (CI) only. None has a devnet record; the old ticks are removed.*

- [ ] **2.1** Deposit: wrong mint → `MintMismatch`; wrong/foreign vault ATA → `VaultMismatch`. *SVM only (`tests/deposit.rs`).*
- [ ] **2.2** Refund: before `event_end` → `RefundNotYetAllowed`; **no-show** after `refund_deadline` →
      `RefundDeadlinePassed`; **checked-in** after `refund_deadline` → **succeeds** (the bypass).
      *Partial: live `RefundNotYetAllowed` (`.issues/084`) and a checked-in refund after end (2026-10-08);
      no live `RefundDeadlinePassed`, bypass after the deadline not run.*
- [ ] **2.3** Double-refund → `AlreadyRefunded`; refund WITHOUT the paired `close_deposit` → `RefundRequiresClose`. *SVM only.*
- [ ] **2.4** `claim_forfeited` of a **checked-in** attendee → `AttendeeCheckedIn` (never forfeitable). *SVM only.*
- [ ] **2.5** Rollover value-integrity: target event different mint → `MintMismatch`; different amount →
      `IncorrectDepositAmount`. *SVM only.*
- [ ] **2.6** **Vault dust-griefing:** airdrop 1 micro-USDC to a settled vault, then `close_event` →
      `VaultNotEmpty`. *SVM only; the earlier "code 15 verified on devnet" has no artefact.*
- [ ] **2.7** Clock boundaries with a **short-lived** real event (event_end / refund_deadline minutes out):
      refund/checkin at the exact boundaries (SVM only tests warped ±1).
- [ ] **2.8** Multi-attendee accounting conservation: N attendees mixing refund / forfeit / rollover, then
      read the escrow and assert `total_deposited == total_refunded + total_forfeited` and vault == 0 before close.
- [ ] **2.9** Load / CU headroom: 50–100 concurrent deposits to one event on a **private (Helius) devnet RPC**
      (public `api.devnet.solana.com` is rate-limited); watch for blockhash-expiry, PDA-init races,
      and refund's inlined sysvar-scan CU cost under many sibling instructions.
- [ ] **2.10** Multi-wallet-adapter: run the refund+close pairing (SEC-010) via Phantom, Solflare, and
      Backpack — some reorder/strip instructions; confirm none trips `RefundRequiresClose` (#22).
- [ ] **2.11** SEC-014 cluster-mismatch guard: app on devnet, wallet on mainnet → signing blocked with a
      clear error.

**Gate:** every reject returns the *expected* error code (not a wrong-reason failure).

---

## Phase 3 — Off-chain integration validation on devnet

- [x] **3.1** Deposit verification reads back the **on-chain `AttendeeDeposit` PDA** (amount + mint + state),
      not just "a confirmed tx signed by the right wallet exists".
      *Done: d6f990e4 (2026-08-13), `worker/tests/deposit_verify_guard.rs`.*
- [ ] **3.2** After `confirm-init`, read back the `EventEscrow` and assert `event_end` / `refund_deadline` /
      `deposit_amount` match what the worker intended (catches the silent 7-day-default horizon in
      `init_escrow_tx_handler`).
      *Partial: the worker only checks the account exists; the 7-day default is still in `escrow/handlers.rs`.*
- [ ] **3.3** Blockhash timing: measure build→land elapsed with a real 10–40s wallet-sign delay; confirm the
      30s-cached, `finalized`-commitment blockhash never causes `BlockhashNotFound`.
- [ ] **3.4** Helius indexer: register the devnet enhanced webhook against the program, drive a deposit, and
      confirm `escrow_indexer` populates D1 for MarkCheckedIn / Refund / ClaimForfeited; test the indexer-lag path.
      *Note: the indexer writes KV, not D1. No devnet webhook registration or lag test is recorded.*
- [ ] **3.5** Idempotency / drift recovery: kill the worker between deposit and confirm; verify
      `recover_and_verify_deposit` self-heals via `getSignaturesForAddress`; call confirm-init twice → same result.
- [ ] **3.6** Negative/tamper: deposit signed by a different wallet → `signer_matched=false`, `verified` stays
      false; replay another attendee's signature → rejected; wrong USDC amount → not verified.

---

## Phase 4 — Mainnet gates (devnet cannot cover — governance / ops)

These are the true long-poles. **None of them are validated by devnet**, and each is required for real funds.

- [ ] **4.1 External security audit** — *not submitted; the package is stale (see Status)* — submit the prepared `docs/audit_submission.md` package (Audit Arena).
      This is the long pole; devnet validation does **not** substitute for it. Note the program is built on the
      pre-release **Quasar** framework (unaudited codegen) — flag that to the auditor.
  - [ ] **4.1a Framework soundness is in audit scope.** Our program contains **no `unsafe`** — the entire
        zero-copy unsafe-soundness burden lives in `quasar_lang`. Per the [zero-copy safety model]
        (https://quasar-lang.com/docs/zero-copy/safety-model), Quasar **v0.1.0 is explicitly un-audited** and its
        soundness rests on **Tree Borrows** aliasing semantics (an "accepted risk", validated only under
        `-Zmiri-tree-borrows`, which cannot cover SBF syscalls/FFI). Because we **pin** the framework
        (`Cargo.lock` + rev-pinned deps, PR #46), we inherit exactly that commit's soundness. The auditor must
        therefore review **the pinned `quasar_lang` version**, not just our handlers — record the exact rev in the
        submission. On our side the safety-model do's are met and re-checkable: non-zero discriminators
        (`EventEscrow=1`/`AttendeeDeposit=2`), `close(dest=…)` zeroes discriminators (revival protection),
        explicit `_padding` (stable layout), `require_distinct` (10 handlers, dup/aliasing guard),
        `validate_version` (8 handlers).
- [ ] **4.2 Upgrade-authority hardening** — move the upgrade authority to a **Squads multisig** (or publish an
      immutability timeline). A single EOA upgrade key on mainnet is a live rug vector for every event vault.
      Document custody + backup of the program-id and upgrade keys.
- [ ] **4.3 Mainnet program** — generate + fund the mainnet program keypair (~1.5 SOL rent), deploy
      `bethere_escrow.so`, set `ESCROW_PROGRAM_ID_MAINNET` in `worker/src/solana_escrow/mod.rs`.
- [ ] **4.4 Reproducible verified build** — install a container runtime (colima/docker), run `solana-verify build`
      and publish the explorer verify-PDA badge, proving on-chain == source publicly.
- [ ] **4.5 Mainnet indexer** — register a mainnet Helius webhook with its own signing secret.
- [x] **4.6 Deploy/rollback rehearsal** *(done by incident: real prod rollbacks in `.handovers/132` and
      `.handovers/138`, plus `post_deploy_smoke.sh` and `staging_parity.sh` as gates)* — on devnet/staging, exercise `worker/deploy.sh` including the
      Wrangler-10013 PUT-API fallback and a `wrangler rollback`; verify served asset Content-Types
      (the 2026-07-26 octet-stream incident — see `handover 132`). See `mainnet_canary_mitigation_runbook.md`:
      because of CF bug 10013 there is **no native % canary** — every deploy is 100%-at-once via PUT, so
      Path A (decouple code-deploy from the `SOLANA_CLUSTER` cutover) + a proven rollback are the only controls.

---

## Sign-off gate (all must be true before mainnet)

- [ ] Phase 0 — devnet binary proven == pinned source; cluster selection fixed + verified.
- [ ] Phase 1 — all 9 instructions confirmed on-chain; flow-harness green (`.last-green` exists).
- [ ] Phase 2 — every adversarial/edge case returns the expected on-chain error; load + boundary + multi-adapter clean.
- [ ] Phase 3 — deposit verification reads the PDA; horizons echo-verified; indexer + idempotency proven.
- [ ] Phase 4 — external audit complete; upgrade authority = multisig/immutable; mainnet program deployed +
      verified-build badge; deploy+rollback rehearsed.

> Reference detail lives in: `devnet_testing_guide.md` (Flows A–D), `devnet_e2e_walkthrough.md` (Flows 1–10),
> `staging_deploy_runbook.md`, `mainnet_canary_mitigation_runbook.md`, `gradual_deploy_runbook.md`,
> `audit_submission.md`. This runbook is the index/gate over them.
