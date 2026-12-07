# 053: Escrow SBPF v3 rebuild, then a mainnet USDC canary

Status: **in progress** on `feature/escrow-sbpf-v3` (branched from develop
ab50fc8f, 7 Dec 2026). Owner (7 Dec): start the v3 rebuild now rather than
after the hackathon.

## Why

BeThere's USDC deposit and refund flow already works on devnet (Worker
routes `/deposit/usdc`, `/escrow/refund`, `/escrow/init`, ...; prod
`SOLANA_CLUSTER = "devnet"`; the mainnet USDC mint was fixed in `.issues/196`).
Real USDC needs the escrow on mainnet, and since Agave 4.5 a new deploy must
be SBPF v3 (`.issues/197`). The escrow's pinned Quasar (3d6fb0d) cannot link
for v3. The turnout program (`.plans/052`) is the worked example.

## Guardrails (owner, 7 Dec)

1. Separate branch and worktree; the hackathon branch is not touched.
2. **The deployed devnet escrow `C6HDeZES…` is not upgraded before judging
   ends (15 Dec 2026):** the turnout market and its live Tuesday event read
   it. Devnet tests of the v3 build use a new throwaway program id.
3. The hackathon comes first: Tuesday 8 Dec 16:00–18:30 support pauses this.

## Steps

1. Quasar 3d6fb0d -> b0de7db in `bethere-escrow`; fix API changes; build
   `--arch v3`; check the ELF says v3.
2. Tests: the 5.8k lines of SVM tests use quasar-svm cf3c06a, which cannot
   load v3 and cannot share a graph with Quasar b0de7db. Same fix as turnout:
   a separate test crate with its own lockfile that loads the built .so.
3. CI: the `escrow-tests` job moves to Agave 4.4.2 and the new test crate.
4. Devnet: deploy the v3 build under a new program id; run the app's flow
   against it (deposit, check-in, refund, rollover) via a staging config
   pointing at that id; record signatures.
5. Audit findings F5/F7/F8 decision; refresh `docs/audit_submission.md`.
6. Owner: audit decision, Squads multisig, mainnet program (~1.5 SOL),
   rotate the Helius key from `.issues/196`.
7. Canary: one RTM, 5 USDC, ~20 seats, alongside THB.

## Owner decisions still open (product)

- No-shows after `refund_deadline`: the escrow lets the organizer claim them
  (`claim_forfeited`); the owner's rule is "nothing forfeited".
- Self-serve refunds: reminder mail, or automatic rollover to credit.
- Attendees need ~0.002 SOL; sponsor it or not.

## Findings so far

- The escrow does not use remaining accounts (only comments mention them),
  so the Quasar change that stopped rejecting duplicate remaining accounts
  does not affect it.
- **Step 1 done (7 Dec):** Quasar b0de7db; the only code change is the
  `cpi::Seed` import in 4 instructions; `zeropod` pinned to Quasar's lock
  (0.3.3). `cargo-build-sbf --arch v3` gives a 70,128-byte v3 binary.
- **Step 2 done (7 Dec):** the SVM tests moved (git mv) to
  `bethere-escrow/svm-tests/` with their own workspace, quasar-svm b5a9363
  and wincode 0.5. All **67** tests (same count as develop) pass against the
  v3 binary. Handing the suite another program's .so fails 37 of them, so it
  does load the file it is given.
- The golden-vector PDA check needs the program's own `#[seeds]` code, which
  the test crate cannot link; it stays in the escrow crate as a host test
  (`src/seeds_golden.rs`, passes).
- **Finding:** 30 of the 67 tests also pass against a wrong program: they
  assert only that something failed, not the error code. Follow-up: pin the
  expected error in each negative test, and a mutation check like
  `bethere-turnout/scripts/mutation_check.py`.
- **Step 4 done (7 Dec), against a local Worker, not staging.** The
  hackathon rule says no staging/prod Worker deploy before submission, so
  the app flow ran through `wrangler dev --local` instead (worktree
  `ec-escrow-e2e`, detached; its `ESCROW_PROGRAM_ID_DEVNET` const patched to
  the test id, never committed; test-only staff identity
  `e2e-organizer@example.test`).
  - Test program `4RmgwUAR1R4qTrRMnRqyfZtc65LUs2GZ8zNbM4aiNbSA` (keypair in
    `~/.config/bethere-escrow-v3-test/`), the step-1 source with only
    `declare_id` changed, `--arch v3` (e_flags 3), 70,128 bytes, deployed in
    slot 530344889 (sig `3AWZ1ngo…`), authority = the turnout test payer.
    `C6HDeZES…` untouched.
  - `test_escrow_devnet.sh`: **34/34** (create_event, deposit, check-in,
    refund+close, deactivate, claim_forfeited filter, close_event). Deposit
    `2xQ2bjKP…` and refund `2gf2rrFJ…` confirmed on chain to invoke
    `4RmgwUAR…`, `err: null`.
  - `test_rollover_devnet.sh`: first run failed at step 10 with
    `Custom(1) RefundNotYetAllowed` and step 13 with `Custom(15)
    VaultNotEmpty`: the script made the target event end 48 h out, then
    refunded at once. The program was right; the script was wrong (its
    29/29 in `.handovers/086` predates `6151b72b`, which began checking
    `meta.err`). Fixed: `TARGET_EVENT_END_SECS` (default 360) plus a wait
    before step 10. Rerun **36/36**: rollover `22mi3oDW…`, target refund
    `4b2Lwao5…`, both events deactivated and closed.
  - Local-only noise, not v3: THB slip upload says "internal error" (no
    R2/Sheets in the minimal `.dev.vars`); the step still passes by design.
- Pre-existing, left alone: the escrow and its tests were never rustfmt-clean
  under today's rustfmt and CI never checked it; the move is a pure rename.
