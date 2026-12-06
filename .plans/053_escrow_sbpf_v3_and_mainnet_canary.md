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
- Pre-existing, left alone: the escrow and its tests were never rustfmt-clean
  under today's rustfmt and CI never checked it; the move is a pure rename.
