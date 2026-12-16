# BeThere Turnout Markets (devnet)

**A prediction market on whether people who paid a deposit will actually
show up, resolved from the check-in records already on chain.**

Built for the Solana "Perps and Prediction Markets" hackathon, 6–8 Dec 2026.
Devnet only, TEST tokens, no real money.

## The problem

Organizers order food and seats for the people they expect, and the sign-up
list is not the room. BeThere is our check-in app for Solana Thailand
meetups. Its records, which are off-chain and not market data, show the gap:

- **Registered:** at Road to Mainnet #1, 25 of the 45 people who registered
  to attend in person came (56%).
- **Paid a deposit:** across Road to Mainnet #1–#6, 90 of 94 people who paid
  a deposit came (96%).

(RTM #1 also took some deposits by hand, so the 56% is everyone who
registered, not a "no deposit" group.)

Source: Solana Thailand DevRel `reports/phase-1/facts.yml`
(`commitment_ladder.registered`, `payers_rtm1_6`), from BeThere's database
and the organizers' payment records.

Paying makes people far more likely to come, but it still does not tell the
organizer *how many* will come. A market on "will at least 80% of depositors check in?" gives the
organizer a live forecast before the day, and gives the community a stake
in the turnout.

## Business model (proposed, not built)

Real-money betting is illegal in Thailand, where our community is, and this
hackathon runs on devnet. So the product we would ship does not take money
for bets:

1. **Free points and sponsor prizes.** Everyone who joins an event gets free
   points to forecast with, like the TEST/USDC on devnet here. A sponsor
   rewards the most accurate forecasters. Nobody risks money, so the
   community can play legally, and the sponsor gets an engaged audience.
2. **A turnout forecast for organizers.** The market exists to produce a
   number the organizer needs: how many of the people who paid will come.
   That drives food, seats and the venue's guest list. BeThere can charge
   organizers for the forecast, or include it in its paid tier.

A fee on winnings is only possible where real-money markets are legal and
licensed; it is not part of the plan for Thailand.

## How it works

1. The organizer runs a BeThere escrow event: each attendee deposits into
   the escrow, and the door scanner marks them `checked_in` on chain.
2. Anyone opens a market on that event: "at least N% of depositors check
   in". Bets go into Yes and No pools until betting closes. The pool ratio
   is the forecast.
3. After the event, **anyone** can resolve it by passing every deposit
   account of the event. The program checks each one and counts
   `checked_in`; winners split the losing pool in proportion to their stake.

## Why Solana

The market settles by reading another program's accounts directly: the same
deposit records the check-in scanner writes. There is no separate price
feed or vote to set up. Each attendee can see their own check-in flag, the
count is public, and anyone can recompute it. Small stakes stay worth it
because transactions cost fractions of a cent.

The organizer is still the source of truth: they set `checked_in`. See
"Who decides the outcome" below.

## What is new this week, and what existed

| New this week (branch `feature/turnout-market`) | Existed before, used read-only |
|---|---|
| The turnout market program (`src/`), deployed to devnet as `6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX` | The BeThere escrow program on devnet, `C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T` (`../bethere-escrow`, not changed) |
| `escrow-view/`: compiles the escrow's own `state.rs` to read its accounts | BeThere's check-in app and its event records |
| Tests (`svm-tests/`, `tests/`) and the guard mutation check | |
| The demo driver (`scripts/demo.py`) and the demo page (`web/`) | |

Every commit on the branch is dated 6–8 Dec 2026.

## Try it

**https://bethere-turnout.pages.dev** (devnet). Set Phantom or Solflare to
Devnet, get free SOL at faucet.solana.com and free devnet USDC at
faucet.circle.com, then RSVP and bet. The featured market is a real
community event: RSVP with 1 devnet USDC, show up by posting gm in a time
window, and the organizer checks people in.

## Evidence on devnet

**Honest run:** 6 deposits, 5 check-ins, market "≥ 80% show up", bets of Yes
10, Yes 30 and No 20 TEST (forecast 67% Yes). It resolved as Yes at 5/6 =
83%. The Yes bettors received 15 and 45 TEST, and the No bettor's claim was
refused. Market:
https://explorer.solana.com/address/3wq3x8kdecNpPTJ21BaFM4FrRRRejBX4qcmgxg3HZRdC?cluster=devnet

**Cheating attempts:** each refused on chain with the expected error.

| Attempt | Refused with | Transaction |
|---|---|---|
| Bet after betting closed | BettingClosed | [3TTifH39…](https://explorer.solana.com/tx/3TTifH39eNrBmuspQmW7x87ywK6KWcVJExGiBBbFFdsCzHAAu45EHFyX36bprmETqnDDe74qme2iD5mvR2kVLiQx?cluster=devnet) |
| Resolve before the event ended | EventNotEnded | [5mq64wxM…](https://explorer.solana.com/tx/5mq64wxMLUkHYraTTahNezyBMZfCnhVTZKGdUJmWu2p6XhxBjFrM4g56C1zFJcnmfxxfMs6SQxA4UU45XwZuCt7C?cluster=devnet) |
| Hide the no-show (pass 5 of 6 deposits) | DepositorCountMismatch | [5bmCeBDq…](https://explorer.solana.com/tx/5bmCeBDqhDXeaX5VkFPXjqNz1ATP8tSihfKR8qCWUXuA9mxjtkezPsnw4LkQvMtc37yQJuVBG9LhHoEAGvwqLocf?cluster=devnet) |
| Pass one deposit twice | DuplicateOrUnordered | [7KPux9Pp…](https://explorer.solana.com/tx/7KPux9PpdVRUoZTAnFYeo64FtUpAiZSjDEjQXRjMzmHT9jQ3vkLAMs5FdsxWxKPYcgBqt4cpjbyhcwRgs6QnCkg?cluster=devnet) |
| Pass a fake deposit (an account the escrow does not own) | IllegalOwner | [3Tuv3VNJ…](https://explorer.solana.com/tx/3Tuv3VNJpj1aH1XfGAZioB2KN5nKAYUfMg1FtrfejWC75TKWZcjxR9NoozERTSPxJohLa8x47WF6dcW3Vjtprtka?cluster=devnet) |
| Resolve a settled market again | MarketNotOpen | [5GwYTXbJ…](https://explorer.solana.com/tx/5GwYTXbJf9GDbA4yyfcfa425VQ4xnE8XFXSj8LCtVoCCgMBM4gqfcY4WG8HUQei3CWqrotREuN5E4vydFq1oBQQb?cluster=devnet) |
| A winner claims twice | AlreadyClaimed | [3YvLcRUE…](https://explorer.solana.com/tx/3YvLcRUEQceeTTLnpVbJX6WaV3ZFpfzu5bkHohiKMAUJ8orDeXCBdEgdTtqaZghb3nG4pQxBE29ivc8iE287ejbf?cluster=devnet) |

**Tests:** 31 tests run against the escrow binary downloaded from devnet.
For each of 14 guards, `scripts/mutation_check.py` removes it, rebuilds and
confirms that the test meant to catch it now fails (17 targeted tests).

**No real attendee money has gone through the escrow.** BeThere's real
deposits were Thai baht paid off-chain. The on-chain demo uses test wallets
on devnet, and the turnout figures above are context, not market data.

## Who decides the outcome

The event organizer marks people checked in on the escrow, so the
organizer is still the source of truth for attendance. What the chain adds:
every attendee can see their own flag, the count is public, and anyone can
recompute it. The organizer's escrow wallet cannot bet on its own events;
a second wallet of theirs could, and the program cannot tell.

## Instructions

| # | Instruction | Who | When |
|---|---|---|---|
| 0 | `create_market(threshold_bps, close_ts)` | anyone | `now < close_ts < event_end` |
| 1 | `bet(side, amount)` | anyone but the escrow organizer | `now < close_ts` |
| 2 | `resolve` + every deposit account, ascending by attendee | anyone | `event_end < now <= event_end + 3 days` |
| 3 | `resolve_partial` + a chunk of them | anyone | same; settles on the last chunk |
| 4 | `claim` | each bettor | after settlement or void |
| 5 | `void_market` | anyone | unresolved after `event_end + 3 days` |

`resolve` fails on a deposit account that is not owned by the escrow
program, not at its PDA, from another event, repeated or out of order, or
when the count does not equal `total_deposited / deposit_amount`.

## Limits

- Devnet and test tokens only. No mainnet, no real money.
- The escrow lets checked-in attendees refund from `event_end`, and a
  refund closes the deposit account. A market must be resolved before the
  first refund; otherwise it can only be voided (all stakes back).
- The escrow stores no event start, so the chain enforces only
  `close_ts < event_end`; closing before the doors open is the creator's
  choice.
- Rounding dust from pro-rata payouts stays in the market vault.
- An RSVP here is a wallet, not a person. Someone betting No could RSVP with
  extra wallets and never show up. The demo closes RSVPs (escrow
  `deactivate_event`) when betting closes, so nobody can add wallets after
  seeing the odds; before that, the organizer is the check. In BeThere
  itself an RSVP is a verified person (Google sign-in, one seat each).

## Build and test

Needs Agave 4.4 or newer: devnet (Agave 4.5) accepts new programs only as
SBPF v3, and older platform-tools cannot build v3. The escrow's own source
still builds with its pinned 3.1.10 toolchain; we do not rebuild it here.

```sh
bethere-turnout/scripts/test.sh                     # v3 build + host tests + SVM tests
python3 bethere-turnout/scripts/mutation_check.py   # removes each guard, expects its test to fail
```

CI runs both on every code change (job `turnout-tests` in
`.github/workflows/ci.yml`, Agave 4.4.2), plus fmt and clippy on both crates.

`test.sh` builds the program with `cargo-build-sbf --arch v3` and checks the
ELF says v3. The SVM tests (`svm-tests/`, their own workspace and lockfile,
because the quasar-svm that loads v3 cannot share a dependency graph with
this Quasar) load that `.so` next to the **escrow binary dumped from
devnet** (fetched once, read-only, into `~/.cache/bethere-turnout/`). They
create the escrow event, deposits and check-ins through the escrow's own
instructions, so the accounts the market reads are what the deployed
escrow really writes.

## Deployed (devnet)

| | |
|---|---|
| Program | `6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX` |
| Binary | SBPF v3, 44,096 bytes, sha256 `10350d018edbd7f4…`; the on-chain bytes equal the tested file |
| Source | commit `e1c0fc35` |
| Upgrade authority | a devnet test key made for this hackathon |

## Demo

**Quickest:** `bethere-turnout/scripts/new_demo.sh <your wallet address> [minutes]`
creates a fresh event and market, funds your wallet with that run's TEST
and 0.2 devnet SOL, and prints the page link plus the next commands.

`scripts/demo.py` runs the demo one step at a time against devnet (or a
local validator). It makes a TEST token (not USDC, no value), fresh keypairs
for 6 attendees and 3 bettors under the `--out` folder, and a
real bethere-escrow event. The payer pays for everything (about 0.21 SOL,
measured on a local validator; 0.18 of it is handed to the 9 test wallets).

```sh
python3 -m venv /tmp/bethere-turnout-venv && /tmp/bethere-turnout-venv/bin/pip install solders
PY=/tmp/bethere-turnout-venv/bin/python
D=bethere-turnout/scripts/demo.py
$PY $D setup --out ~/.config/bethere-turnout/demo-devnet/ --minutes 12   # mint, wallets, escrow event, 6 deposits
$PY $D market                    # ">= 80% check in", bets: Yes 10, Yes 30, No 20
$PY $D checkin                   # organizer checks in 5 of 6 (before event_end)
$PY $D resolve                   # waits for event_end on the chain clock, then resolves
$PY $D claim                     # Yes bettors get 15 and 45; the No claim is refused (121)
$PY $D status                    # any time
```

Defaults: `--rpc https://api.devnet.solana.com`,
`--payer ~/.config/bethere-turnout/payer.json`. It refuses mainnet URLs.
State lives in `state.json` in the `--out` folder, so each phase can be
re-run; pass the same `--out` to every phase, and use a new folder for a new
demo (the devnet run of 6 Dec used `demo-devnet/`).

To rehearse locally, load both programs into a test validator on its own
ports (another tool may already hold 8899), then pass `--rpc`:

```sh
solana-test-validator --reset --ledger /tmp/turnout-ledger --rpc-port 18899 \
  --faucet-port 19900 --gossip-port 18000 --dynamic-port-range 18001-18030 \
  --bpf-program C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T ~/.cache/bethere-turnout/bethere_escrow.devnet.so \
  --bpf-program 6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX ~/.cargo/target-turnout-v3/deploy/bethere_turnout.so
```

Do not run `quasar dump` on the `.so` you will deploy: it rewrites the file
in place (we saw it turn an SBPF v0 build into v1). Rebuild with
`scripts/test.sh` before deploying.

## Demo page

`web/` is a static page (no build step) that reads one market straight from
devnet and lets a Wallet Standard wallet (Phantom, Solflare) bet, resolve
and claim. It runs locally only; nothing is hosted.

```sh
# public: https://bethere-turnout.pages.dev (featured market) or ?market=<address>
# local:  cd bethere-turnout/web && python3 -m http.server 8766 --bind 127.0.0.1
# optional: &rpc=<url> (default https://api.devnet.solana.com; mainnet URLs are refused)
```

It shows the forecast (Yes pool / both pools) next to the turnout: live from
the escrow's deposit accounts (`getProgramAccounts`, size 96, event at offset
34) while the market is open, and the tally the program recorded once it is
settled. Bet, RSVP (escrow deposit), Settle & claim (resolve with every
deposit account, ascending by attendee, plus claim, in one transaction),
Resolve and Take my deposit back (escrow refund + close_deposit) build the
same instructions as `scripts/demo.py`; program errors show
by name. The wallet needs a TEST token account: the demo payer mints TEST in
`setup`, so for your own wallet mint some to it first. The past-event panel
is off-chain context from BeThere records (25 of 45 = 56%; 90 of 94 = 96%,
from devrel-helper `reports/phase-1/facts.yml`), not market data.

Libraries load from esm.sh at pinned versions (`@solana/web3.js@1.99.0`,
`@wallet-standard/app@1.1.1`, `bs58@6.0.0`, `buffer@6.0.3`).
