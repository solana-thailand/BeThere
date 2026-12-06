# 052: BeThere Turnout Markets (hackathon spec, 5 Dec 2026)

Status: **in progress** on `feature/turnout-market` (branched from develop
ab50fc8f on 6 Dec 2026). Copied from the draft
`~/projects/bethere-turnout/.plans/001_turnout_market_spec.md`; the
"Decisions on this branch" section at the end records where the build
differs from that draft and why.

**Decision (owner, 5 Dec): build inside ~/event-checkin as a BeThere module (sustainable path).**

Hackathon: Perps and Prediction Markets, hackathons.solana.com/hackathons/perps-and-prediction-markets
Deadline: Tue 8 Dec 2026 16:00 ET = **Wed 9 Dec 04:00 Bangkok**. Aim to submit Tue 8 Dec 20:00 Bangkok.
Judging question: "could this be a real product that people will actually use?" (real user and problem,
working end-to-end demo, why Solana, execution). Only work done during the hackathon counts: this repo is new;
BeThere escrow is an existing dependency and must be named as such in the submission.

## Problem (real, ours)
Organisers order food and seats for the people they think will come, and the list is not the room.
Do NOT quote "67 registered, 25 came" for RTM #1: the 67 is the Luma list, which includes 20 invite-only names who never
registered and people who could not be reached for follow-up when registration moved from Luma to BeThere (owner, 5 Dec).
Owner-chosen figure (3 Oct): 25 of 45 in-person who registered came (56%). With a deposit, 90 of 94 payers came across RTM #1-#6.
(Source: devrel-helper reports/phase-1/facts.yml `rtm1_registered` / `payers_rtm1_6`; recheck before quoting.)
The leak itself is part of the problem: sign-up on one platform, follow-up on another, contacts lost in between.
A market on "how many depositors will show up" gives the organiser a live forecast and gives the community a stake.

## Why Solana (the hook)
The market resolves itself from another program's accounts. BeThere escrow (devnet, `C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T`,
Quasar, `event-checkin/bethere-escrow/src/state.rs`) already stores, per attendee, `AttendeeDeposit { checked_in }` and per event
`EventEscrow { deposit_amount, total_deposited, event_end }`. Anyone can call `resolve` with the deposit PDAs; the program
checks them and counts `checked_in`. No separate oracle feed or vote, but the organiser who sets `checked_in` is still the
source of truth; what chain adds is that every attendee can see their own flag and the count is public and recomputable.
**No real attendee money has gone through the escrow** (event-checkin README: devnet only; RTM deposits were THB, records in D1).
So there is no real on-chain turnout yet: the demo runs on a devnet event with test wallets, labelled as such, and the
RTM #1-#6 figures are off-chain context from D1, not market data.

## Program (Anchor, devnet)
- `create_market(escrow, threshold_bps, close_ts)`: binary question "checked-in / depositors >= threshold". close_ts <= event start.
- `bet(side: Yes|No, amount)`: USDC (devnet) into the market vault until close_ts. Parimutuel pools: simplest correct mechanism for 3 days.
- `resolve(remaining_accounts = every AttendeeDeposit of the escrow)`, after `event_end`:
  - each account owned by the escrow program id, discriminator 2, version 1, `event == escrow`, PDA seeds `["deposit", escrow, attendee]` re-derived, no duplicates;
  - count must equal `total_deposited / deposit_amount` (all depositors present, none hidden);
  - outcome = checked_in * 10_000 >= threshold_bps * count.
  - Too many accounts for one TX: allow chunked `resolve_partial` with a running tally and a bitmap or sorted-attendee cursor.
- `claim`: winners get stake + pro rata share of the losing pool. If one side is empty, everyone is refunded.
- Read escrow accounts by raw bytes (layout in state.rs, 1-byte discriminator), not by importing Quasar types.

## Trust and limits (say these in the README; judges reward honesty)
- `checked_in` is set by the organiser authority, so the organiser is the de-facto oracle; they must not trade their own market (not enforceable on chain; disclose).
- Devnet only, test USDC. Real-money betting is illegal in Thailand; no mainnet, no real money in this hackathon.
- Deposit/forfeit policy in BeThere is still open; this market does not depend on forfeits.
- Not built: pm-AMM pricing (stretch goal for the $1,000 PREDICT bounty), per-person markets (privacy).
- Roadmap only (owner asked 5 Dec): events on other platforms (Luma etc.). Their check-in counts are not on chain and
  only the host can read them, so resolution would need an organiser-signed attestation with a bond and a dispute window,
  and only with the host's consent. Say it in the README/video as "next", do not build it this week.

## Demo (devnet, end to end)
1. Create a devnet escrow event with ~6 test wallets via `event-checkin/scripts/e2e/` (run, do not edit that repo).
2. Create a market "at least 80% show up"; 3 wallets bet (one page, Wallet Standard: Solflare/Phantom; Solflare is a judge partner).
3. Organiser checks in 5 of 6; after event_end anyone presses Resolve; winners claim.
4. Page shows the forecast (pool ratio) next to the actual turnout, plus RTM #1-#6 history as context.

## Days
- Sat 5-Sun 6: program + LiteSVM tests (fake escrow accounts with exact byte layout; plant a wrong owner, duplicate, missing depositor, wrong event: each must fail).
- Mon 7: devnet deploy, real escrow event, page.
- Tue 8: 2-3 min video, README (problem, how it resolves, limits), submit by 20:00 Bangkok; edits allowed until close.

## Submission text must say
New this week: the market program, resolver, page. Existing: BeThere escrow (devnet) and its check-in flow, used read-only.

## Owner rules for this branch (6 Dec)

- Program `bethere-turnout/` beside `bethere-escrow/`, Quasar like the escrow; switch to Anchor 1.2.1 reading bytes
  per state.rs only if Quasar blocks for more than half a day.
- `bethere-escrow/` is not edited. No staging/prod Worker deploy before submission; a demo page is separate or behind
  a flag that is off by default. Devnet only, freshly generated test keypairs.
- All hackathon work lives on this branch, so judges can see what was built this week.
- Figures: 25/45 (56%) and 90/94 payers, re-measured before use with the source named. Never "67 → 25", never
  "no oracle needed", never "real users on chain".
- Push, PR and submit only on the owner's word. Report before the devnet deploy.

## Decisions on this branch

1. **Escrow state is imported, not retyped.** The draft said "read raw bytes, don't import Quasar types"; the owner
   (6 Dec) said import the escrow state directly. `bethere-escrow/src/lib.rs` keeps `mod state` private and the
   escrow is not edited, so a normal crate dependency is impossible. Instead `bethere-turnout/escrow-view/` is a
   small lib crate that compiles the escrow's own `state.rs` and `errors.rs` unchanged through `#[path]`, with
   `declare_id!` set to the escrow program id. Quasar's `#[account]` sets `OWNER = crate::ID`, so the owner and
   discriminator checks point at the escrow program, and any change to the escrow layout changes ours at compile
   time.
2. **Resolution race with refunds.** In the escrow, check-in is allowed while `now <= event_end`, refund from
   `now >= event_end`, and every refund must be paired with `close_deposit`, which deletes the deposit account.
   So the "all depositors present" check can only pass before the first refund. `resolve` therefore requires
   `now > event_end`, and a market not resolved by `resolve_deadline` (event_end + 3 days) can be voided by anyone,
   which refunds every stake. Say this in the README.
3. **Duplicates across chunks.** `resolve_partial` takes deposits in strictly ascending attendee order and keeps
   only a cursor (the last attendee) plus two counters, so a duplicate inside or across chunks fails. If
   `total_deposited` changes between chunks (a late deposit), the tally restarts from that chunk.
4. **No event start on chain.** The escrow stores only `event_end`, so `close_ts < event_end` is the on-chain rule;
   "close before the doors open" is the creator's choice, shown on the page.
5. **The escrow organizer wallet cannot bet** on its own events (checked in `bet`). Another wallet of theirs still
   can; disclose that.

## Progress

### 6 Dec 2026: program and tests (no devnet deploy yet)

- `bethere-turnout/`: Quasar program (same pinned revs as the escrow), id
  `6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX` from a keypair generated for
  this hackathon (kept outside the repo, `~/.config/bethere-turnout/`). Quasar
  writes its own `bethere_turnout-keypair.json` into the target dir; deploy
  must pass `--program-keypair` with ours or the address will not match.
- Instructions: create_market, bet, resolve, resolve_partial, claim,
  void_market. Errors start at 100 so they never collide with the escrow's
  0..=22, which the escrow view's `validate_version` returns.
- Tests (`bethere-turnout/tests/`, 30): the happy path drives the **real
  escrow .so** (create_event, deposit, mark_checked_in), then the market. The
  guard tests change one thing each: deposit owned by another program, escrow
  owned by another program, non-PDA address, duplicate in one tx (Quasar's own
  `RemainingAccountDuplicate` 3016 fires first), duplicate across chunks, out
  of order, missing depositor (one shot and chunked), deposit from another
  event, another event's escrow, resolve before/at event_end, after the
  window, twice, bet at/after close, organizer bet, bad side/zero stake,
  bad close time/threshold, claim before settlement, claim twice. Each guard
  suite has a control test that must pass unchanged.
- `scripts/mutation_check.py`: removes each of 14 guards in turn, rebuilds,
  and runs its tests: all 16 targeted tests failed with their guard removed,
  and the clean rebuild is green. (With the event check removed, the
  "another event" account is still rejected by the PDA check with a
  different code; the test pins the code, so it fails.)
- Not covered by a mutant: the escrow-owner check at create_market comes from
  the same `Account<T>` type as the deposit owner check, which is covered.

### 6 Dec 2026, evening: devnet deploy and first devnet demo

- **Devnet now takes only SBPF v3 for new programs.** Devnet and testnet run
  Agave 4.5.0-rc.1. New deploys of the same code were refused as v0 and v1
  ("sbpf_version … not enabled"); a v2 build failed the CLI verifier. The
  repo's `scripts/check_sbpf_v3_gate.sh` still prints "closed" (it only sees
  feature keys the 3.1.10 CLI knows), so it is a false calm now. The deployed
  v0 escrow keeps running, but it can no longer be *upgraded* on devnet
  without a v3 rebuild (`.issues/123`; outside this branch).
- The owner installed Agave 4.4.2 (platform-tools v1.57). Turnout moved to
  Quasar b0de7db (the escrow's 3d6fb0d does not link for v3); code changes:
  `cpi::Seed`, `RemainingAccount`, `zeropod` pinned to Quasar's lock. The new
  Quasar resolves a repeated remaining account instead of rejecting it (the
  old one returned 3016), so our ascending-order check is now the only
  in-transaction duplicate guard; `duplicate_deposit_fails` expects our 111.
- SVM tests moved to `bethere-turnout/svm-tests/` (own workspace and lockfile:
  the quasar-svm that loads v3 needs solana-address >= 2.6, this Quasar
  pins < 2.6). They load the v3 build and the **escrow binary dumped from
  devnet** (sha256 `327738fce0d1cc4e…`). 31 tests green; mutation check: 14
  guards removed one at a time, all 17 targeted tests failed; clippy and fmt
  clean on both crates. Commit `e1c0fc35`.
- **Deployed:** `6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX`, SBPF v3,
  44,096 bytes, sha256 `10350d018edbd7f4…`, slot 530118899; the dumped
  on-chain bytes equal the tested file. Upgrade authority = the hackathon
  payer `CLfSRubH…` (devnet test key, funded by the owner from the faucet).
  The two buffers left by the refused v0/v1 attempts were closed.
- **Demo run on devnet** (`scripts/demo.py`, `--out demo-devnet/`): TEST mint
  `7eZRUtRo…` (not USDC, no value), 9 fresh wallets, real escrow event
  `9N6CQG9n…` (id 1796563981), 6 deposits of 15 TEST; market `3wq3x8kd…`
  "≥ 80% check in"; bets Yes 10, Yes 30, No 20 (implied Yes 67%); 5 of 6
  checked in; resolved **ResolvedYes, 5/6 = 83%** right after event_end
  (tx `kMibHmVM…`); Yes bettors ended at 105 and 115 TEST (stakes 10 and 30
  plus 5 and 15), the No bettor at 80 and their claim was refused (121); the
  vault ended at 0. Payer spent 0.19 SOL on the demo.

Open questions for the owner: is the 3-day resolve window right (it is a
program constant; changing it means a redeploy)? Demo page local-only or
hosted?

## Figures for the submission (source and re-check)

Both figures come from `solana-thailand-devrel-helper/reports/phase-1/facts.yml`,
status `verified` there. They are **off-chain context from BeThere's D1 and
the owner's records, not market data**: no attendee money has gone through
the escrow.

| Figure | facts.yml key | Source line (abridged) |
|---|---|---|
| 25 of 45 in-person registrants came (56%), RTM #1, no deposit system | `commitment_ladder.registered` | "owner's sheet confirmed 3 Oct 2026 and D1; staff (the owner) and the speaker row not counted; the 20 invite-only names never registered" |
| 90 of 94 in-person deposit payers came (96%), RTM #1–#6 | `payers_rtm1_6` | "#1 16/16 hand record; #2 15/15; #3 12/12; #4 16/14; #5 14/13; #6 21/20 (D1 live, measured 7 Oct) … staff not counted" |

Not the same thing as `rtm1_registered` (25 of 46 = 54%, which counts one
more row); the spec chose 25/45. Never quote "67 → 25" (the 67 is the Luma
list incl. 20 invite-only names who never registered).

**What can be re-measured.** RTM #1 (hand record) and #2 (owner record) are
not in D1 as payments, so they stand on the owner's records. RTM #3–#6 are in
D1. Auto mode blocks remote D1 reads, so the owner runs this read-only query
and compares it with the per-event pairs above (it does not drop staff by
name, so a row the facts file excluded as staff/owner can make it one higher):

```sql
SELECT e.name,
       COUNT(DISTINCT a.id) AS payers,
       COUNT(DISTINCT CASE WHEN a.checked_in_at IS NOT NULL THEN a.id END) AS came
  FROM attendees a
  JOIN events e        ON e.id = a.event_id
  JOIN thb_deposits d  ON d.attendee_id = a.id AND d.event_id = a.event_id
 WHERE a.participation_type = 'in_person'
   AND d.verified = 1 AND d.amount_thb > 0
 GROUP BY e.id
 ORDER BY e.event_start_ms;
```

```sh
cd worker && npx wrangler d1 execute bethere-db --remote --command "<the query>"
```

### 6 Dec 2026, night: cheating attempts on devnet, and the demo page

Second devnet run (`--out demo-devnet-2/`, `demo.py attack` at each stage).
Every attempt was sent with preflight skipped, so the refused transaction is
on chain with its logs; each was refused with exactly the expected error:

| Stage | Attempt | Refused with | Tx |
|---|---|---|---|
| after close | late bet | BettingClosed (102) | `3TTifH39…` |
| after close, before event_end | resolve early | EventNotEnded (107) | `5mq64wxM…` |
| after event_end | resolve hiding the no-show (5 of 6) | DepositorCountMismatch (112) | `5bmCeBDq…` |
| after event_end | one deposit passed twice | DuplicateOrUnordered (111) | `7KPux9Pp…` |
| after event_end | fake deposit (the escrow vault, a token account) | IllegalOwner | `3Tuv3VNJ…` |
| settled | resolve again | MarketNotOpen (103) | `5GwYTXbJ…` |
| settled | a winner claims twice | AlreadyClaimed (115) | `3YvLcRUE…` |

Then the honest path: resolved ResolvedYes 5/6 = 83% (`3o8xSM7L…`); Yes
bettors received 15 and 45 TEST, the No claim refused (121), vault 0.

Demo page (`bethere-turnout/web/`, commit `5318f022`, local only): forecast
from the pools next to the live check-in count read from the escrow;
RTM #1–#6 figures labelled off-chain. Checked headless on devnet: the
resolved market renders correctly (desktop and 390 px), the live count moved
0 → 5 of 6 on an open market, and a bet placed through the page (mock Wallet
Standard wallet holding a demo key) moved the Yes pool 40 → 41 (`2NxGsQHo…`).
Not yet checked: a real Phantom/Solflare extension (the mock exercised the
signTransaction fallback, not signAndSendTransaction), and Resolve/Claim
through the page on devnet.

**Re-checked 2026-12-06 (owner granted the read; prod D1, read-only, the
query above):**

| Event | D1 payers / came | facts.yml | Difference |
|---|---|---|---|
| RTM #3 | 13 / 13 | 12 / 12 | 1 row who came (facts: owner excluded) |
| RTM #4 | 18 / 16 | 16 / 14 | 2 rows who came (facts: owner and 1 staff excluded) |
| RTM #5 | 15 / 14 | 14 / 13 | 1 row who came |
| RTM #6 | 21 / 20 | 21 / 20 | none (facts: 0 staff) |

Every difference is a row that came, i.e. the staff/owner exclusions the
facts file documents; identities were not listed (no names printed). RTM #1
(16/16) and #2 (15/15) rest on the owner's hand records and were not
re-measured. The headline 90 of 94 stands; 25 of 45 (RTM #1) also rests on
the owner's sheet of 3 Oct and was not re-measured here.

### 7 Dec 2026: public demo page (owner go: Cloudflare Pages)

- Separate Cloudflare Pages project `bethere-turnout` (classic Pages, created
  with `--force` once because wrangler 4.162 delegates Pages to Workers),
  production https://bethere-turnout.pages.dev, preview alias
  `preview.bethere-turnout.pages.dev`. Static files from
  `bethere-turnout/web/`; the BeThere Worker is not involved.
- `_headers`: CSP (self + esm.sh scripts; connect only to the public devnet
  RPC), frame-ancestors none, nosniff; `featured.json` (no-store) names the
  market opened when the link has no `?market=`.
- Checked on the preview: headers served, featured market loads, mock wallet
  connects, no console or CSP errors.
- Deploy: `cd bethere-turnout && npx wrangler pages deploy web --project-name
  bethere-turnout --branch main` (no `--force` after the first create).
- Token: `demo.py setup --token usdc` uses Circle devnet USDC
  (4zMMC9…DncDU) so visitors get it at faucet.circle.com; amounts scaled to
  1 USDC deposits and bets of 1/3/2. Waiting on devnet USDC in the payer.

### Real event for the submission: Tuesday "gm window" (7 Dec, owner: "do as recommended")

Market `4929e1JfgeM7rXUD4mWFPeVF4mCiMSdqoKSSFjQGXg9v` on escrow event
`5vasb7Li…` (Circle devnet USDC, 1 USDC RSVP), run folder
`~/.config/bethere-turnout/gm-window-tue/`. Featured on
https://bethere-turnout.pages.dev with its description (`featured.json`).

| Bangkok time | Step | Who |
|---|---|---|
| now → Tue 16:00 | RSVP + bet on the page | community |
| Tue 16:00 | `close-rsvps` (no RSVP wallets added after seeing the odds) | owner |
| 16:00 → 18:00 | showing up = posting gm + wallet address in the chat | community |
| before 18:30 | `checkin --attendee <addresses>` (the escrow refuses after 18:30) | owner |
| after 18:30 | Settle & claim, then Take my deposit back | community |

Owner commands (TURNOUT_RPC keeps them off the rate-limited public RPC; the
Helius key stays in the shell):

```sh
cd ~/worktrees/event-checkin/ec-turnout
export TURNOUT_RPC="https://devnet.helius-rpc.com/?api-key=$(rg -o '^HELIUS_API_KEY=(.*)$' -r '$1' ~/event-checkin/worker/.dev.vars | tr -d '"')"
PY=/tmp/bethere-turnout-venv/bin/python; D=bethere-turnout/scripts/demo.py; O=~/.config/bethere-turnout/gm-window-tue/
$PY $D rsvps       --out $O                    # any time
$PY $D close-rsvps --out $O                    # at 16:00
$PY $D checkin     --out $O --attendee A,B,C   # before 18:30
$PY $D status      --out $O                    # any time
```

Tested end to end on devnet before opening it (round 6, mock visitor, public
page): RSVP, bet, close-rsvps, check-in by address, a late RSVP refused on
chain (EventNotActive), Settle & claim in one transaction, deposit back; the
visitor ended with exactly the USDC it started with. Rounds 1–5 found and
fixed: probe timing, a same-second event-id collision (now random ids), and
the public RPC rate-limiting this machine (page now makes far fewer calls;
scripts retry 429 and can use TURNOUT_RPC).
