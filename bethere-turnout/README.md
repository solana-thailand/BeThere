# BeThere Turnout Markets (devnet)

A yes/no market on one BeThere escrow event: "will at least N% of the
people who paid a deposit check in?" Stakes are test USDC on devnet,
pooled parimutuel. After the event anyone can resolve the market by
handing the program every deposit account of that event; the program
checks each one and counts `checked_in`.

Built in the Solana "Perps and Prediction Markets" hackathon week
(6–8 Dec 2026). The BeThere escrow (`../bethere-escrow`, devnet program
`C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T`) existed before and is used
read-only; this program does not change it.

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

## Build and test

Needs Agave 4.4 or newer: devnet (Agave 4.5) accepts new programs only as
SBPF v3, and older platform-tools cannot build v3. The escrow's own source
still builds with its pinned 3.1.10 toolchain; we do not rebuild it here.

```sh
bethere-turnout/scripts/test.sh                     # v3 build + host tests + SVM tests
python3 bethere-turnout/scripts/mutation_check.py   # removes each guard, expects its test to fail
```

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
cd bethere-turnout/web && python3 -m http.server 8766 --bind 127.0.0.1
# open http://127.0.0.1:8766/?market=<market address>
# optional: &rpc=<url> (default https://api.devnet.solana.com; mainnet URLs are refused)
```

It shows the forecast (Yes pool / both pools) next to the turnout: live from
the escrow's deposit accounts (`getProgramAccounts`, size 96, event at offset
34) while the market is open, and the tally the program recorded once it is
settled. Bet, Resolve (every deposit account, ascending by attendee) and
Claim build the same instructions as `scripts/demo.py`; program errors show
by name. The wallet needs a TEST token account: the demo payer mints TEST in
`setup`, so for your own wallet mint some to it first. The past-event panel
is off-chain context from BeThere records (25 of 45 = 56%; 90 of 94 = 96%,
from devrel-helper `reports/phase-1/facts.yml`), not market data.

Libraries load from esm.sh at pinned versions (`@solana/web3.js@1.99.0`,
`@wallet-standard/app@1.1.1`, `bs58@6.0.0`, `buffer@6.0.3`).
