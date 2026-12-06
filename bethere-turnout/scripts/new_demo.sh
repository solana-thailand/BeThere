#!/usr/bin/env bash
# One command for a fresh demo market on devnet, funded for your own wallet.
#
#   bethere-turnout/scripts/new_demo.sh <your wallet public address> [minutes] [betting-minutes] [mode]
#
# mode "test" (default): 6 simulated attendees and 3 bettors with a fresh TEST
#   token; your wallet gets 100 TEST.
# mode "rsvp": a fresh real-RSVP event with Circle devnet USDC and no
#   simulated anyone: you RSVP and bet from the page with your own faucet
#   USDC (faucet.circle.com). Use it to show the RSVP flow again with a wallet
#   that already RSVP'd elsewhere: every run is a new event and market.
#
# minutes          how long the demo event lasts (default 30)
# betting-minutes  how long betting stays open from now (default: minutes - 5)
#
# It runs demo.py setup + market + fund into a new folder under
# ~/.config/bethere-turnout/, then prints the page link and the commands for
# the next steps (checkin, attack, status). Devnet and TEST tokens only.
set -euo pipefail
wallet="${1:?usage: new_demo.sh <wallet public address> [minutes] [betting-minutes]}"
minutes="${2:-30}"
betting="${3:-$((minutes - 5))}"
mode="${4:-test}"
if [ "$betting" -lt 1 ] || [ "$betting" -ge "$minutes" ]; then
  echo "betting-minutes must be at least 1 and less than minutes" >&2; exit 1
fi
here="$(cd "$(dirname "$0")/.." && pwd)"
venv=/tmp/bethere-turnout-venv
if [ ! -x "$venv/bin/python" ]; then
  python3 -m venv "$venv" && "$venv/bin/pip" install -q solders
fi
py="$venv/bin/python"
demo="$here/scripts/demo.py"
out="$HOME/.config/bethere-turnout/demo-$(date +%Y%m%d-%H%M%S)/"

case "$mode" in
  test)
    "$py" "$demo" setup  --out "$out" --minutes "$minutes" | tail -n 1
    "$py" "$demo" market --out "$out" --close-before $(( (minutes - betting) * 60 )) | grep -E "^market |implied"
    "$py" "$demo" fund   --out "$out" --to "$wallet" | tail -n 2 ;;
  rsvp)
    "$py" "$demo" event  --out "$out" --token usdc --minutes "$minutes" | tail -n 2
    "$py" "$demo" market --out "$out" --no-bets --close-before $(( (minutes - betting) * 60 )) | grep -E "^market "
    "$py" "$demo" fund   --out "$out" --to "$wallet" --sol 0.05 | tail -n 2 ;;
  *) echo "mode must be test or rsvp" >&2; exit 1 ;;
esac
market="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["market"])' "$out/state.json")"

cat <<MSG

Open the page:
  https://bethere-turnout.pages.dev/?market=$market
(local copy: cd $here/web && python3 -m http.server 8766, then http://127.0.0.1:8766/?market=$market)

Betting is open for $betting min; the event ends in $minutes min.
Next steps (same folder every time):
  $py $demo checkin --out $out   # test mode: organizer checks in 5 of 6 (before the event ends)
  $py $demo checkin --out $out --attendee <address>   # rsvp mode: check in real RSVPs
  $py $demo close-rsvps --out $out                    # rsvp mode: when betting closes
  $py $demo attack  --out $out   # after the event ends, BEFORE pressing Resolve
  $py $demo status  --out $out   # any time
MSG
