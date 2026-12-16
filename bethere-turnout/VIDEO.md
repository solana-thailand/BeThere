# Demo video: script and recording plan (2–3 min)

Narration is in English. Everything shown is devnet with TEST tokens, so
keep the "Devnet · TEST tokens · no real money" banner on screen.

## Before recording (about 20 minutes ahead)

The demo event lasts 12 minutes from `setup`: betting closes 5 minutes
before the end, and check-in must happen before the end. Start fresh:

```sh
PY=/tmp/bethere-turnout-venv/bin/python; D=bethere-turnout/scripts/demo.py
O=~/.config/bethere-turnout/demo-video/          # a new folder for each take
$PY $D setup  --out $O --minutes 12
$PY $D market --out $O                            # prints the market address
$PY $D fund   --out $O --to <your wallet's public address>   # this run's TEST + 0.2 SOL
# open https://bethere-turnout.pages.dev/?market=<market address>
# (the public page; a local copy also works: cd bethere-turnout/web && python3 -m http.server 8766)
```

- Phantom or Solflare is set to **devnet**. Each `setup` makes its own TEST
  token, so run `fund` after every `setup`: it mints that run's TEST to your
  wallet and sends 0.2 devnet SOL (only the public address is needed).
- **Try one bet through the page with the real wallet before you record.**
  Only a mock wallet has been tested so far.
- Open the Explorer tab for the program:
  https://explorer.solana.com/address/6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX?cluster=devnet

## Script

**0:00–0:25 · The problem** (show the page's "Past BeThere events" card)

> We run Solana Thailand meetups with BeThere, our own check-in app. The
> sign-up list is never the room. At our first Road to Mainnet, 25 of the 45
> people who registered to come in person showed up. When people paid a
> deposit, 90 of 94 came, across six meetups. Deposits make people come,
> but the organizer still has to guess how many: food, seats, the venue's
> guest list.

**0:25–0:50 · The idea** (show the market card)

> BeThere Turnout Markets is a prediction market on that number: will at
> least 80% of the people who paid a deposit actually check in? The bets
> are the forecast. This market is 67% Yes right now.

**0:50–1:30 · Live** (bet with the wallet; in a terminal run `demo.py
checkin`; the page's live count goes up)

> I bet Yes from my wallet. At the door, the organizer scans people in. That
> check-in is written on chain by the BeThere escrow, a program that existed
> before this week, and the page reads it live: five of six are in.

**1:30–2:05 · Try to cheat** (after `event_end`, before Resolve: run
`demo.py attack` in a terminal, then open one refused transaction in
Explorer)

> What if someone hides the no-show to push the number up? Refused: the
> count must match the deposits the escrow recorded. Pass a deposit twice:
> refused. A fake account: refused, because the escrow does not own it. Bet
> after close: refused. All of it on chain, here.

**2:05–2:30 · Settle and claim** (press **Settle & claim**: one transaction
resolves the market and pays you; then, on the real event, **Take my deposit
back**; optionally run `demo.py attack` once more to show resolve-twice and
claim-twice refused)

> After the event, anyone can settle the market. Resolve passes every
> deposit account of this event. The program checks that each one really
> belongs to the escrow and to this event, and that nobody is missing, then
> counts. Five of six is 83%, so Yes wins, and winners split the No pool.

**Optional, 10 s · The real event** (open https://bethere-turnout.pages.dev,
the featured "gm window" market)

> And this one is live: our community RSVPs with devnet USDC, shows up by
> posting gm in a time window, and the same program settles it. [Say the
> real numbers from Tuesday: N wallets, N RSVPs, N showed up.]

**2:30–2:55 · Honest limits, and what's next**

> To be clear: the organizer is still the one who marks people checked in.
> What the chain adds is that every attendee can see their own flag and
> anyone can recompute the count. Everything here is devnet with test
> tokens; no real attendee money has gone through the escrow. As a
> product, the bets would be free points with sponsor prizes, and the
> forecast is what organizers pay for. Built this
> week: the market program, the resolver and this page. Next, events on
> other platforms, whose check-ins are not on chain, would need a signed
> report from the organizer, backed by a bond and open to disputes, and only
> with the host's agreement.

## Timing on the day

| Minute after `setup` | On screen |
|---|---|
| 0–6 | problem, idea, a live bet |
| before 12 | `checkin` (the escrow refuses check-in after the event ends) |
| after 12 | `attack` (hide the no-show, double deposit, fake deposit, late bet), then Settle & claim |

Betting closes at minute 7. Bet before then, or the bet itself is refused
with `BettingClosed`, which is also worth showing.
