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

Needs the Solana toolchain and the `quasar` CLI (same as the escrow).

```sh
bethere-turnout/scripts/test.sh              # builds both programs, runs all tests
python3 bethere-turnout/scripts/mutation_check.py   # removes each guard, expects its test to fail
```

Both use `CARGO_TARGET_DIR=~/.cargo/target-turnout` unless you set one.
The tests load the real escrow `.so` and drive its own instructions, so the
accounts the market reads are what the escrow really writes.
