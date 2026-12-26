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

Before the mainnet deploy (step 6), from the Solana Foundation guide
<https://solana.com/upgrades/sbpfv3-programs>, checked 2026-12-11:

- **Verifiable build pin (missing).** `solana-verify` picks its build image
  from `[workspace.metadata.cli]`. `bethere-escrow/Cargo.toml` has none. Add
  `[workspace.metadata.cli]` with `solana = "4.4.2"` (the guide's example is
  4.3.0; use the version CI builds with), then check that
  `solana-verify build --cargo-build-sbf-args="--arch v3"` gives the same hash
  as our own build before running `verify-from-repo` on the mainnet id.
- **Quasar version.** The guide lists "Quasar v0.1.0" as the minimum for v3.
  We pin git rev `b0de7db` (committed 2026-07-13), whose crate version is
  `0.0.0`. The quasar repo has no tags and crates.io has only 0.0.0, so it
  cannot be compared to v0.1.0. Our build is v3 (`llvm-readelf -h` prints
  `Flags: 0x3`) and passes the 67 SVM tests and the devnet e2e. Ask the
  Quasar maintainers which rev is v0.1.0, or move to their first tagged
  release once there is one, before the mainnet build.

Readings that day (Agave 4.4.2, `scripts/check_sbpf_v3_gate.sh`): SIMD-0500
active on devnet (epoch 1224) and testnet (1097), mainnet pending until epoch
1111. The deployed devnet escrow `C6HDeZES…`, dumped from chain, is
`Flags: 0x0` (v0): it still runs, but can only be upgraded with the v3 build.
The guide's own status table said "Not activated" on every cluster; the chain
is the source of truth, not that table.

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
  - **Done (7 Dec).** Of the 30, 14 are host-only by design (3 golden
    vectors, 11 reference-oracle, 1 client-shape test); the other 15 now pin
    their error via `expect_ix_err` (`svm-tests/src/tests/mod.rs`). Against
    the wrong binary only the 14 host tests + 1 still pass.
    `deactivate_event_wrong_organizer` gets Quasar `InvalidPda` (3002): the
    escrow PDA is seeded by the organizer, so the address check rejects
    before `has_one`.
  - `bethere-escrow/scripts/mutation_check.py` (CI step "Guard mutation
    check") finds every `constraints(...)`, `has_one(...) @` and
    `return Err(...)` in `src/` and removes each in turn; the full suite must
    fail. **First run: 22 of 49 guards survived**, i.e. no test noticed them
    gone. 9 are redundant (the account address is a PDA of the same key, so
    the address check rejects first; one is a dead helper,
    `introspection::require_close_deposit_follows_refund`, never called) and
    are listed in `ACCEPTED` with the reason. 12 were real gaps, now covered
    by `svm-tests/src/tests/guard_gaps.rs` (17 tests: 5 baselines that must
    succeed + 12 one-field changes with pinned codes): wrong mint/vault in
    claim_forfeited, close_event, refund, rollover (source and target vault);
    `NoForfeitedFunds`; close_event's accounting branch; create_event zero
    deposit and end in the past. `refund.rs:120` (the sysvar length check)
    cannot be removed: the program then has a reachable panic and does not
    link, so it cannot ship. **Now: 49 mutants, 39 caught, 9 accepted, 1
    does not build, 0 survivors.** Suite 67 -> 84. ~2 min locally.
  - Cleanup candidate (not done, not essential): the dead introspection
    helper.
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

## Devnet upgrade done (26 Dec 2026)

- **Owner call (26 Dec):** upgrade the deployed devnet escrow `C6HDeZES…`
  in place with the v3 build (overrides the 7 Dec guardrail now that the
  build is judged), then rehearse the lunch-deposit cancel on staging.
- **Build:** pull 375 head `bbf9f281`,
  `~/.cargo/target-escrow-v3/deploy-v3/bethere_escrow.so`, 74,176 bytes,
  sha256 `165b8238fb270ffb8ee59ae71926db0a9ef29d5b7d195c214b1b75c7f5e357b4`.
- **Upgrade:** sig `3oNPpgQ9jBh92AJJAHiHrBfZxAAZpyFciFz8i3ewysvU7pzGkJY6En2dVvpd2ucpStLxyZxDveDHrLdNvGWwTA5G`,
  slot 537284170; `solana program dump` matches the build byte for byte.
  Needed the 4.4.2 CLI (3.1.10 refuses a v3 ELF). No airdrop needed:
  authority `9Bz7…` held ~0.97 SOL, buffer `GFtbjsk…` untouched. Existing
  instruction encodings unchanged (only discriminators 9/10 added), so the
  live worker stayed compatible with no deploy.
- **Landed:** pull 375 merged to `feature/escrow-sbpf-v3` (`c70a79d9`),
  PR 397 merged to develop (`e2e31880`), staging deployed
  `91c8b30c-864d-49d2-8b4d-2a0a3fef771d`. Devnet e2e (deposit, check-in,
  refund) and a cancel rehearsal passed against the upgraded program.
- **Tooling bug found (26 Dec):** `wait_for_confirmation` reported PASS for
  a TX that finalized with an on-chain error — a second refund attempt on
  an already-refunded deposit came back `IllegalOwner` while the step said
  confirmed. On-chain check proved the first refund (sig `nZZcUoho…`,
  11:50:43Z) had already emptied the vault and closed the deposit, so no
  test USDC was stranded; the staging refund queue was showing a stale
  record. Fix: `fix/e2e-failed-tx-pass` `d8d36ce7` checks `.err` from
  `getSignatureStatuses` before PASS.
- **Remaining:** owner-driven staging rehearsal on
  `cancel-rehearsal-26-dec` (init → deposit → cancel → refund, exercising
  the admin panels in a real wallet browser); prod release; then cancel the
  real lunch escrow `Hv33PKkc…` from prod admin.
