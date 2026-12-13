# 199: Running the shabu lunch on the devnet USDC escrow: findings before the first real escrow event since June

**Status:** open. A list, not a fix. Nothing here blocks the 19 Dec event;
none of the on-chain items can change before it (see item 1).
**Found:** 2026-12-13, session `event-checkin-60`, preparing
`solana-developer-thailand-shabu-lunch-dec-2026` (19 Dec 2026, 11:30–13:30,
30 seats) to take a 1 USDC devnet deposit through the escrow. The last event
on the escrow was the IslandDAO V4 demo in June.

## What was checked, and how

- **The deployed program still runs.** `scripts/e2e_devnet_test.sh
  --skip-setup --non-interactive` on staging, 2026-12-13: create escrow,
  deposit 1 USDC, webhook verify, `mark_checked_in`, refund (PDA closed), all
  finalized. "E2E Devnet Test — ALL PASSED", escrow `RoPC9rr3…`. Program
  `C6HDeZES…` (SBPF v0, last deployed slot 477757276, upgrade authority
  `9Bz7…`).
- **Prod points at the same program on devnet.** `/api/health` on prod
  (`git:4aad10ce`): `escrow_cluster: devnet`, `rpc_cluster: devnet`.
  (`nft_cluster: mainnet-beta` is the deliberate badge split.)
- **Prod faucet.** `/api/sandbox/config` on prod: faucet `Fh9m2o…` held 59
  devnet USDC and 4.94 SOL on 2026-12-13; USDC mint `4zMMC9…` (the same mint
  the escrow takes).
- **Attendee cost.** The run's attendee wallet ended 0.00001 SOL lower (two
  fees) and with its 1 USDC back. The deposit account's rent is paid up front
  and returned by the refund.

Not checked here: the real event (its escrow is not initialized yet), the
admin page's Initialize Escrow with the owner's wallet on prod, and any
mobile wallet. Those are the owner's run.

## Findings

1. **Nothing on chain can change before the event.** SIMD-0500 refuses new
   SBPF v0 deploys and upgrades on devnet (`.issues/123`, `.issues/197`), the
   v3 build lives on `feature/escrow-sbpf-v3`, and `C6HDeZES` is not to be
   upgraded before 15 Dec. The two issues do not disagree: running the
   deployed program works (above); changing it does not. Every on-chain rule
   below is fixed for this event.
2. **The deposit cannot come back before the event ends.** `refund.rs:74`
   refuses a refund while `clock < event_end`. For this event that is 13:30 on
   19 Dec. A test deposit made on the real event stays locked until then, so
   the full cycle (deposit → check-in → refund) can only be rehearsed before
   the event on a separate event that ends sooner.
3. **Attendees must come back and sign their own refund.** The refund is a
   transaction the attendee signs on `/deposit/{id}` after the event. Nothing
   reminds them. Someone checked in on chain can do it any time after 13:30;
   someone who is not can do it only until `refund_deadline`
   (`event_end` + `refund_deadline_hours`, default 168 h). A reminder
   message after the event is worth more than any code change here.
4. **The on-chain check-in is a second signature at the door.** The scanner's
   check-in is off-chain. Marking it on chain (`mark_checked_in`) needs the
   organizer wallet to sign, per attendee, and only until `event_end`
   (`mark_checked_in.rs:39`). If the door skips it, the attendee is a no-show
   on chain: their refund window closes after 7 days, after which the admin
   page offers "Claim Forfeited" to the organizer. That button and its
   wording ("forfeited deposits (no-shows)") contradict the owner rule that
   nothing is forfeited (`deposit-policy-decisions`).
5. **The attendee's wallet must be on devnet.** The deposit is sent by the
   wallet (`signAndSendTransaction`, `deposit/js_interop.rs:126`), so a wallet
   left on mainnet sends it to mainnet, where it fails. The cluster check
   (`check_wallet_cluster`) lets a wallet through when it cannot tell the
   cluster, which is the usual case. This is the most likely place an
   attendee gets stuck; the instructions must say it first.
6. **The faucet allows 3 grants per IP per day** (`IP_FAUCET_GRANTS_PER_DAY`)
   and 50 per day in total. Several people claiming from one office, campus or
   venue network will hit the IP limit; claiming the day before, from home,
   avoids it.
7. **Time and amount freeze at Initialize.** `event_end`, `refund_deadline`
   and the USDC amount are written into the escrow at init, and the update
   handler refuses to change the amount afterwards (SEC-002). Set the amount
   and confirm the time before initializing.
8. **THB = 0 hides PromptPay.** `thb_payment.rs:60` shows PromptPay only when
   the THB amount is above 0, so leaving the PromptPay id on the event is
   harmless. Not a bug; noted because it was asked.

9. **An event with `refund_deadline_hours = 0` shows no refund deadline,
   while the chain enforces 7 days.** The init handler falls back to
   `event_end + 7 days` when the hours are 0
   (`handlers/deposit/escrow/handlers.rs:99`), but the deposit status and the
   deposit page only show a deadline when the hours are above 0. Events made
   through the API without the field (a staging check on 2026-12-13 had 0)
   tell a no-show nothing about the 7-day limit. Read the real event's value
   before Initialize; setting 168 then matches what the chain will hold.

## Prod changes, 2026-12-13

- **Event amounts set through the API, not D1.** One
  `PUT /api/events/{id}` with an admin token, body
  `{"deposit_amount_usdc":1000000,"deposit_amount_thb":0,"refund_deadline_hours":1}`,
  then read back until three reads in a row agreed. Fields that changed:
  `deposit_amount_usdc` 0 → 1000000 and `deposit_amount_thb` 1 → 0.
  `refund_deadline_hours` was already 1, the owner's choice ("คืนเงินภายใน
  1 ชั่วโมง"), so item 9 does not apply to this event. Name, time, place,
  `in_person_capacity` 30, visibility (private) and `escrow_status` (none)
  did not change.
- **What 1 hour means on chain** (`bethere-escrow/src/kani.rs`
  `refund_window_exclusive`): Initialize will store
  `refund_deadline = event_end + 3600` (14:30 on the 19th). An attendee
  marked checked in on chain can refund at any time after 13:30, with no
  deadline. A no-show can refund only from 13:30 to 14:30; after that the
  organizer can call `claim_forfeited` on that deposit. No one should press
  it, because the owner's rule is that nothing is forfeited (item 4). KV deposit
  status is kept for 90 days after the deadline (`cleanup.rs`), so a late
  checked-in refund still finds its record.
- **Release deployed before the rehearsal:** main `8d03f3af` (pull 365),
  Worker version `e32cd30e`, D1 backup taken first. Read-only checks pass:
  both shells and their assets are served with the right types, and
  `/api/health` reports the build.

- **Escrow initialized by the owner, 2026-12-14,** from the Edit Event panel,
  signed with the owner's own wallet `AqdrF1bMEayzZC72R7SxsC2KFqybT5rHPYswkFWe5Mkn`
  (no other key). Escrow `Hv33PKkcRtbANTcM5ttMsBb2cNntGjhNK2WvCFPUVq2v`, vault
  `8E6HJNWiC1cJ3wsH45btoA4VS3pNXwDYfYMBpYGWAA7y`. Read back from devnet and
  matched against the event config: organizer, on-chain event id, mint
  `4zMMC9sr…` (Circle devnet USDC), deposit 1000000, `event_end` 1797661800
  (19 Dec 13:30 +07), `refund_deadline` +3600 s (14:30), active, totals 0,
  vault owned by the escrow PDA with 0 USDC. `/api/escrow/health` says
  consistent. The event was already public with 0 registrants.

## Reopen trigger

The escrow v3 upgrade (`.issues/123`) is the point where items 2–4 can be
reconsidered on chain. Items 3, 5 and 6 are product and copy work that do not
need the program.
