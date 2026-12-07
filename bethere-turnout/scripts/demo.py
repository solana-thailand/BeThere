#!/usr/bin/env python3
"""BeThere Turnout Markets demo driver (devnet or a local validator).

Runs the demo step by step, one phase per command, so it can be shown on
camera:

  setup    --token test: a fresh TEST mint; --token usdc: Circle devnet USDC
           (anyone can get it from faucet.circle.com); 6 attendees + 3 bettors (new
           keypairs), a real bethere-escrow event and 6 deposits
  market   create the market "at least 80% of depositors check in"; 3 bets
  event    a real escrow event for real RSVPs (no simulated attendees);
           --token usdc --end "YYYY-MM-DD HH:MM"; then `market --no-bets`
  rsvps    list who deposited and who is checked in
  close-rsvps  stop new deposits (run it when betting closes)
  fund     give an outside wallet (--to <public address>) this run's TEST
           tokens and a little SOL, so it can bet from the demo page
  checkin  the organizer (payer) checks in 5 of the 6, before event_end;
           with --attendee a,b,c it checks in those real RSVPs instead
  resolve  wait for event_end on the chain clock, then resolve with every
           deposit account (ascending by attendee)
  attack   try to cheat, on chain: what it tries depends on the timeline
           (late bet; resolve too early; hide the no-show; pass a deposit
           twice; a fake deposit; resolve twice; claim twice). Each must be
           refused with its exact error; the refused transactions land on
           chain so they can be opened in Explorer.
  claim    each bettor claims; the losing bettor's claim is expected to fail
  status   market fields, implied Yes probability, actual turnout, links

All keys are generated here and saved under --out (dir 700, files 600).
Nothing here is real money: the token is a test mint we create.

Needs `solders` (python3 -m venv /tmp/bethere-turnout-venv &&
/tmp/bethere-turnout-venv/bin/pip install solders).
"""
import argparse
import base64
import json
import os
import pathlib
import secrets
import struct
import sys
import time
import urllib.parse
import urllib.request

from solders.hash import Hash
from solders.instruction import AccountMeta, Instruction
from solders.keypair import Keypair
from solders.message import Message
from solders.pubkey import Pubkey
from solders.system_program import CreateAccountParams, TransferParams, create_account, transfer
from solders.transaction import Transaction

ESCROW = Pubkey.from_string("C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T")
TURNOUT = Pubkey.from_string("6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX")
TOKEN = Pubkey.from_string("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
SYSTEM = Pubkey.from_string("11111111111111111111111111111111")
RENT = Pubkey.from_string("SysvarRent111111111111111111111111111111111")

DECIMALS = 6
UNIT = 10**DECIMALS
# Two token modes. "test": a fresh mint per run that we control (works on a
# local validator too). "usdc": Circle's devnet USDC, which anyone can get
# from faucet.circle.com, so visitors can bet with their own wallets; the
# payer must hold devnet USDC, and amounts are small to fit the faucet.
USDC_DEVNET = Pubkey.from_string("4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU")
PROFILES = {
    "test": {"symbol": "TEST", "deposit": 15, "wallet": 100, "bets": [10, 30, 20], "fund": 100},
    "usdc": {"symbol": "USDC (devnet)", "deposit": 1, "wallet": 4, "bets": [1, 3, 2], "fund": 0},
}
THRESHOLD_BPS = 8_000
BETTORS = [("bettor-yes-1", 1), ("bettor-yes-2", 1), ("bettor-no-1", 0)]
N_ATTENDEES = 6
N_CHECKED_IN = 5
SOL_PER_WALLET = 20_000_000  # 0.02 SOL: rent for a deposit/position account + fees
MINT_LEN, TOKEN_ACCOUNT_LEN = 82, 165
MARKET_LEN = 255

STATUS = {0: "Open", 1: "ResolvedYes", 2: "ResolvedNo", 3: "Void"}
ERRORS = {
    100: "InvalidThreshold", 101: "InvalidCloseTime", 102: "BettingClosed", 103: "MarketNotOpen",
    104: "InvalidAmount", 105: "InvalidSide", 106: "OrganizerCannotBet", 107: "EventNotEnded",
    108: "ResolveWindowClosed", 109: "WrongEvent", 110: "WrongDepositAddress",
    111: "DuplicateOrUnordered", 112: "DepositorCountMismatch", 113: "InconsistentEscrow",
    114: "NotSettled", 115: "AlreadyClaimed", 116: "VoidNotAllowed", 117: "MarketMismatch",
    118: "MintMismatch", 119: "VaultMismatch", 120: "Overflow", 121: "NothingToClaim",
    122: "VersionMismatch",
}


class TxError(Exception):
    def __init__(self, err, logs, sig=None):
        super().__init__(str(err))
        self.err, self.logs, self.sig = err, logs, sig

    def custom_code(self):
        # {"InstructionError": [i, {"Custom": n}]}
        try:
            return self.err["InstructionError"][1]["Custom"]
        except (KeyError, TypeError, IndexError):
            return None


# ---------------------------------------------------------------- RPC

class Rpc:
    def __init__(self, url):
        self.url = url

    def call(self, method, params=None):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params or []}).encode()
        req = urllib.request.Request(
            self.url, data=body,
            headers={"Content-Type": "application/json", "User-Agent": "Mozilla/5.0 (bethere-turnout-demo)"},
        )
        # The public devnet RPC answers bursts with 429; an organizer command
        # at 16:00 must not fail on that, so retry for about a minute.
        for attempt in range(9):
            try:
                with urllib.request.urlopen(req, timeout=30) as r:
                    out = json.loads(r.read())
                break
            except urllib.error.HTTPError as e:
                if e.code == 429 and attempt < 8:
                    time.sleep(min(2 ** attempt, 15))
                    continue
                raise
        if "error" in out:
            raise RuntimeError(out["error"])
        return out["result"]

    def blockhash(self):
        return Hash.from_string(self.call("getLatestBlockhash", [{"commitment": "confirmed"}])["value"]["blockhash"])

    def account(self, key):
        v = self.call("getAccountInfo", [str(key), {"encoding": "base64", "commitment": "confirmed"}])["value"]
        return None if v is None else base64.b64decode(v["data"][0])

    def lamports(self, key):
        return self.call("getBalance", [str(key), {"commitment": "confirmed"}])["value"]

    def rent(self, size):
        return self.call("getMinimumBalanceForRentExemption", [size])

    def chain_time(self):
        slot = self.call("getSlot", [{"commitment": "confirmed"}])
        return self.call("getBlockTime", [slot])

    def send(self, ixs, payer, signers, label, on_chain_failure=False):
        """Send and confirm. With on_chain_failure, preflight is skipped so a
        transaction the program refuses still lands on chain (fee paid,
        visible in Explorer with its logs) and TxError carries its signature."""
        tx = Transaction(signers, Message(ixs, payer.pubkey()), self.blockhash())
        raw = base64.b64encode(bytes(tx)).decode()
        opts = {"encoding": "base64", "preflightCommitment": "confirmed"}
        if on_chain_failure:
            opts["skipPreflight"] = True
        try:
            sig = self.call("sendTransaction", [raw, opts])
        except RuntimeError as e:
            err = e.args[0]
            data = err.get("data", {}) if isinstance(err, dict) else {}
            raise TxError(data.get("err", err), data.get("logs") or []) from None
        for _ in range(120):
            st = self.call("getSignatureStatuses", [[sig]])["value"][0]
            if st and st.get("confirmationStatus") in ("confirmed", "finalized"):
                if st.get("err"):
                    sim = self.call("simulateTransaction", [raw, {"encoding": "base64", "sigVerify": False}])
                    raise TxError(st["err"], sim["value"].get("logs") or [], sig)
                print(f"  {label}: {sig}")
                return sig
            time.sleep(0.5)
        raise RuntimeError(f"{label}: not confirmed in 60 s ({sig})")


# ---------------------------------------------------------------- keys and state

def new_event_id():
    # Random, not the clock: two runs started in the same second once asked
    # the escrow for the same PDA (AccountAlreadyInitialized).
    return secrets.randbits(53)


def load_kp(path):
    return Keypair.from_bytes(bytes(json.loads(pathlib.Path(path).read_text())))


def save_kp(kp, path):
    path.write_text(json.dumps(list(bytes(kp))))
    os.chmod(path, 0o600)


def pda(seeds, program):
    return Pubkey.find_program_address(seeds, program)[0]


def escrow_pda(organizer, event_id):
    return pda([b"escrow", bytes(organizer), struct.pack("<Q", event_id)], ESCROW)


def deposit_pda(escrow, attendee):
    return pda([b"deposit", bytes(escrow), bytes(attendee)], ESCROW)


def market_pda(creator, escrow, bps):
    return pda([b"market", bytes(creator), bytes(escrow), struct.pack("<H", bps)], TURNOUT)


def vault_pda(market):
    return pda([b"vault", bytes(market)], TURNOUT)


def position_pda(market, bettor):
    return pda([b"position", bytes(market), bytes(bettor)], TURNOUT)


class Demo:
    def __init__(self, args):
        self.rpc = Rpc(args.rpc)
        self.payer = load_kp(os.path.expanduser(args.payer))
        self.out = pathlib.Path(os.path.expanduser(args.out))
        self.out.mkdir(parents=True, exist_ok=True)
        os.chmod(self.out, 0o700)
        self.state_path = self.out / "state.json"
        self.state = json.loads(self.state_path.read_text()) if self.state_path.exists() else {}
        self.args = args

    @property
    def profile(self):
        return PROFILES[self.state.get("token", self.args.token)]

    @property
    def sym(self):
        return self.profile["symbol"]

    def bets(self):
        return [(n, side, a * UNIT) for (n, side), a in zip(BETTORS, self.profile["bets"])]

    def payer_usdc(self):
        r = self.rpc.call("getTokenAccountsByOwner", [str(self.payer.pubkey()), {"mint": str(USDC_DEVNET)},
                                                       {"encoding": "jsonParsed", "commitment": "confirmed"}])["value"]
        if not r:
            sys.exit(f"the payer {self.payer.pubkey()} holds no devnet USDC: get some at "
                     "https://faucet.circle.com (Solana Devnet) and run again")
        best = max(r, key=lambda a: int(a["account"]["data"]["parsed"]["info"]["tokenAmount"]["amount"]))
        return Pubkey.from_string(best["pubkey"]), int(best["account"]["data"]["parsed"]["info"]["tokenAmount"]["amount"])

    def give_tokens(self, mint, dest, amount):
        """Instruction that puts `amount` of this run's token into `dest`."""
        if self.state.get("token") == "usdc":
            src, have = self.payer_usdc()
            if have < amount:
                sys.exit(f"the payer has {have / UNIT:g} devnet USDC, needs {amount / UNIT:g}: "
                         "top up at https://faucet.circle.com (Solana Devnet)")
            # SPL Token Transfer (3): [source w, destination w, owner s]
            return Instruction(TOKEN, bytes([3]) + struct.pack("<Q", amount), [
                AccountMeta(src, False, True), AccountMeta(dest, False, True),
                AccountMeta(self.payer.pubkey(), True, False)])
        return self.mint_to(mint, dest, amount)

    def save(self):
        self.state_path.write_text(json.dumps(self.state, indent=2))
        os.chmod(self.state_path, 0o600)

    def kp(self, name):
        path = self.out / f"{name}.json"
        if path.exists():
            return load_kp(path)
        k = Keypair()
        save_kp(k, path)
        return k

    def link(self, key, kind="address"):
        url = self.args.rpc
        if "devnet" in url:
            q = "cluster=devnet"
        elif "mainnet" in url:
            sys.exit("refusing: this demo is devnet/localnet only")
        else:
            q = "cluster=custom&customUrl=" + urllib.parse.quote(url, safe="")
        return f"https://explorer.solana.com/{kind}/{key}?{q}"

    def need(self, key, phase):
        if key not in self.state:
            sys.exit(f"run `{phase}` first (state has no {key})")
        return self.state[key]

    # ---- SPL token helpers (hand-built instructions)

    def new_token_account(self, owner, mint, holder_kp):
        lam = self.rpc.rent(TOKEN_ACCOUNT_LEN)
        return [
            create_account(CreateAccountParams(
                from_pubkey=self.payer.pubkey(), to_pubkey=holder_kp.pubkey(),
                lamports=lam, space=TOKEN_ACCOUNT_LEN, owner=TOKEN)),
            # InitializeAccount3 (18): [account w, mint r], data = 18 || owner
            Instruction(TOKEN, bytes([18]) + bytes(owner),
                        [AccountMeta(holder_kp.pubkey(), False, True), AccountMeta(mint, False, False)]),
        ]

    def mint_to(self, mint, dest, amount):
        return Instruction(TOKEN, bytes([7]) + struct.pack("<Q", amount), [
            AccountMeta(mint, False, True), AccountMeta(dest, False, True),
            AccountMeta(self.payer.pubkey(), True, False)])

    def token_balance(self, ta):
        d = self.rpc.account(Pubkey.from_string(ta))
        return struct.unpack_from("<Q", d, 64)[0] if d else 0

    # ---- phases

    def setup(self):
        p = self.payer
        start_lamports = self.rpc.lamports(p.pubkey())
        self.state.setdefault("payer_start_lamports", start_lamports)
        print(f"payer {p.pubkey()}  {start_lamports / 1e9:.4f} SOL")

        self.state.setdefault("token", self.args.token)
        if "mint" not in self.state and self.state["token"] == "usdc":
            _, have = self.payer_usdc()
            need = (N_ATTENDEES * self.profile["deposit"] + len(BETTORS) * self.profile["wallet"]) * UNIT
            if have < need:
                sys.exit(f"the payer has {have / UNIT:g} devnet USDC; this run needs {need / UNIT:g}. "
                         "Top up at https://faucet.circle.com (Solana Devnet)")
            self.state["mint"] = str(USDC_DEVNET)
            self.save()
        if "mint" not in self.state:
            mint = self.kp("test-mint")
            lam = self.rpc.rent(MINT_LEN)
            ixs = [
                create_account(CreateAccountParams(from_pubkey=p.pubkey(), to_pubkey=mint.pubkey(),
                                                   lamports=lam, space=MINT_LEN, owner=TOKEN)),
                # InitializeMint2 (20): decimals, mint authority, no freeze authority
                Instruction(TOKEN, bytes([20, DECIMALS]) + bytes(p.pubkey()) + bytes([0]),
                            [AccountMeta(mint.pubkey(), False, True)]),
            ]
            self.rpc.send(ixs, p, [p, mint], "TEST token mint (not USDC)")
            self.state["mint"] = str(mint.pubkey())
            self.save()
        mint = Pubkey.from_string(self.state["mint"])
        print(f"token: {self.sym}, mint {mint} (6 decimals, no value)")

        wallets = self.state.setdefault("wallets", {})
        names = [f"attendee-{i}" for i in range(1, N_ATTENDEES + 1)] + [b[0] for b in BETTORS]
        for name in names:
            if name in wallets:
                continue
            kp = self.kp(name)
            ta = self.kp(f"{name}-ta")
            ixs = [transfer(TransferParams(from_pubkey=p.pubkey(), to_pubkey=kp.pubkey(), lamports=SOL_PER_WALLET))]
            ixs += self.new_token_account(kp.pubkey(), mint, ta)
            amount = (self.profile["deposit"] if name.startswith("attendee") else self.profile["wallet"]) * UNIT
            ixs.append(self.give_tokens(mint, ta.pubkey(), amount))
            self.rpc.send(ixs, p, [p, ta], f"fund {name}")
            wallets[name] = {"pubkey": str(kp.pubkey()), "ta": str(ta.pubkey())}
            self.save()

        if "escrow" not in self.state:
            now = self.rpc.chain_time()
            event_id = new_event_id()
            event_end = now + self.args.minutes * 60
            escrow = escrow_pda(p.pubkey(), event_id)
            vault = self.kp(f"escrow-vault-{event_id}")
            ixs = self.new_token_account(escrow, mint, vault)
            data = bytes([0]) + struct.pack("<QQqq", event_id, self.profile["deposit"] * UNIT, event_end, event_end + 7 * 24 * 3600)
            ixs.append(Instruction(ESCROW, data, [
                AccountMeta(p.pubkey(), True, True), AccountMeta(escrow, False, True),
                AccountMeta(mint, False, False), AccountMeta(vault.pubkey(), False, True),
                AccountMeta(RENT, False, False), AccountMeta(TOKEN, False, False),
                AccountMeta(SYSTEM, False, False)]))
            self.rpc.send(ixs, p, [p, vault], "bethere-escrow create_event")
            self.state.update(event_id=event_id, escrow=str(escrow), escrow_vault=str(vault.pubkey()),
                              event_end=event_end)
            self.save()
        event_id = self.state["event_id"]
        escrow = Pubkey.from_string(self.state["escrow"])
        print(f"escrow event {event_id}: {self.link(escrow)}")

        deposits = self.state.setdefault("deposits", {})
        for i in range(1, N_ATTENDEES + 1):
            name = f"attendee-{i}"
            if name in deposits:
                continue
            a = self.kp(name)
            dep = deposit_pda(escrow, a.pubkey())
            ix = Instruction(ESCROW, bytes([1]) + struct.pack("<Q", event_id), [
                AccountMeta(a.pubkey(), True, True), AccountMeta(escrow, False, True),
                AccountMeta(mint, False, False), AccountMeta(dep, False, True),
                AccountMeta(Pubkey.from_string(wallets[name]["ta"]), False, True),
                AccountMeta(Pubkey.from_string(self.state["escrow_vault"]), False, True),
                AccountMeta(RENT, False, False), AccountMeta(TOKEN, False, False),
                AccountMeta(SYSTEM, False, False)])
            self.rpc.send([ix], a, [a], f"deposit {name}")
            deposits[name] = str(dep)
            self.save()
        print(f"{len(deposits)} deposits of {self.profile['deposit']} {self.sym} in the escrow; event ends at chain time {self.state['event_end']}")

    def event(self):
        """A real escrow event for real RSVPs: no simulated attendees. People
        deposit from the demo page; the organizer (payer) checks them in."""
        p = self.payer
        self.state.setdefault("token", self.args.token)
        self.state.setdefault("payer_start_lamports", self.rpc.lamports(p.pubkey()))
        self.state["mint"] = str(USDC_DEVNET) if self.state["token"] == "usdc" else self.state.get("mint")
        if not self.state["mint"]:
            sys.exit("event needs --token usdc (visitors bring their own devnet USDC)")
        mint = Pubkey.from_string(self.state["mint"])
        if "escrow" not in self.state:
            now = self.rpc.chain_time()
            if self.args.end:
                end_local = time.mktime(time.strptime(self.args.end, "%Y-%m-%d %H:%M"))
                event_end = int(end_local)
            else:
                event_end = now + self.args.minutes * 60
            if event_end <= now + 120:
                sys.exit(f"event end must be in the future (chain now {now})")
            event_id = new_event_id()
            escrow = escrow_pda(p.pubkey(), event_id)
            vault = self.kp(f"escrow-vault-{event_id}")
            ixs = self.new_token_account(escrow, mint, vault)
            data = bytes([0]) + struct.pack("<QQqq", event_id, self.profile["deposit"] * UNIT, event_end,
                                            event_end + 7 * 24 * 3600)
            ixs.append(Instruction(ESCROW, data, [
                AccountMeta(p.pubkey(), True, True), AccountMeta(escrow, False, True),
                AccountMeta(mint, False, False), AccountMeta(vault.pubkey(), False, True),
                AccountMeta(RENT, False, False), AccountMeta(TOKEN, False, False),
                AccountMeta(SYSTEM, False, False)]))
            self.rpc.send(ixs, p, [p, vault], "bethere-escrow create_event (real RSVPs)")
            self.state.update(event_id=event_id, escrow=str(escrow), escrow_vault=str(vault.pubkey()),
                              event_end=event_end, deposits={}, wallets={})
            self.save()
        print(f"escrow event {self.state['event_id']}: {self.link(Pubkey.from_string(self.state['escrow']))}")
        print(f"  ends {time.strftime('%Y-%m-%d %H:%M', time.localtime(self.state['event_end']))} local time;"
              f" RSVP deposit {self.profile['deposit']} {self.sym}")

    def close_rsvps(self):
        """Stop new deposits (escrow deactivate_event). Do it when betting
        closes: otherwise someone could add RSVP wallets that never show up
        after seeing the odds. Check-ins and refunds still work."""
        p = self.payer
        escrow = Pubkey.from_string(self.need("escrow", "event"))
        ix = Instruction(ESCROW, bytes([6]) + struct.pack("<Q", self.state["event_id"]), [
            AccountMeta(p.pubkey(), True, True), AccountMeta(escrow, False, True)])
        self.rpc.send([ix], p, [p], "deactivate_event (RSVPs closed)")

    def market(self):
        p = self.payer
        escrow = Pubkey.from_string(self.need("escrow", "setup"))
        mint = Pubkey.from_string(self.state["mint"])
        market = market_pda(p.pubkey(), escrow, THRESHOLD_BPS)
        if "market" not in self.state:
            now = self.rpc.chain_time()
            event_end = self.state["event_end"]
            close_ts = max(now + 30, event_end - self.args.close_before)
            if close_ts >= event_end:
                sys.exit(f"too late to open a market: event_end {event_end}, chain now {now}")
            data = bytes([0]) + struct.pack("<Hq", THRESHOLD_BPS, close_ts)
            ix = Instruction(TURNOUT, data, [
                AccountMeta(p.pubkey(), True, True), AccountMeta(escrow, False, False),
                AccountMeta(market, False, True), AccountMeta(mint, False, False),
                AccountMeta(vault_pda(market), False, True), AccountMeta(RENT, False, False),
                AccountMeta(TOKEN, False, False), AccountMeta(SYSTEM, False, False)])
            self.rpc.send([ix], p, [p], "create_market (>= 80% check in)")
            self.state.update(market=str(market), close_ts=close_ts)
            self.save()
        print(f"market: {self.link(market)}")
        bets = self.state.setdefault("bets", {})
        for name, side, amount in ([] if self.args.no_bets else self.bets()):
            if name in bets:
                continue
            b = self.kp(name)
            data = bytes([1, side]) + struct.pack("<Q", amount)
            ix = Instruction(TURNOUT, data, [
                AccountMeta(b.pubkey(), True, True), AccountMeta(market, False, True),
                AccountMeta(escrow, False, False), AccountMeta(position_pda(market, b.pubkey()), False, True),
                AccountMeta(mint, False, False),
                AccountMeta(Pubkey.from_string(self.state["wallets"][name]["ta"]), False, True),
                AccountMeta(vault_pda(market), False, True), AccountMeta(RENT, False, False),
                AccountMeta(TOKEN, False, False), AccountMeta(SYSTEM, False, False)])
            self.rpc.send([ix], b, [b], f"bet {name}: {'Yes' if side else 'No'} {amount / UNIT:g} {self.sym}")
            bets[name] = {"side": side, "amount": amount}
            self.save()
        self.status()

    def mark(self, dep, label):
        p = self.payer
        escrow = Pubkey.from_string(self.state["escrow"])
        ix = Instruction(ESCROW, bytes([2]) + struct.pack("<Q", self.state["event_id"]), [
            AccountMeta(p.pubkey(), True, True), AccountMeta(escrow, False, False),
            AccountMeta(dep, False, True)])
        self.rpc.send([ix], p, [p], f"mark_checked_in {label}")

    def checkin(self):
        self.need("escrow", "setup")
        if self.args.attendee:
            # Real RSVPs: check in the given wallet addresses (the organizer
            # signs; the escrow refuses once the event has ended).
            wanted = {a.strip() for a in self.args.attendee.split(",") if a.strip()}
            rows = {str(who): (dep, came) for dep, who, came, _ in self.chain_deposits()}
            for a in sorted(wanted):
                if a not in rows:
                    print(f"  {a}: no deposit in this event (did they RSVP?)")
                elif rows[a][1]:
                    print(f"  {a}: already checked in")
                else:
                    self.mark(rows[a][0], a)
            return
        done = self.state.setdefault("checked_in", [])
        for i in range(1, N_CHECKED_IN + 1):
            name = f"attendee-{i}"
            if name in done:
                continue
            self.mark(Pubkey.from_string(self.state["deposits"][name]), name)
            done.append(name)
            self.save()
        print(f"checked in {len(done)} of {N_ATTENDEES}; attendee-{N_ATTENDEES} did not come")

    def chain_deposits(self):
        """Every AttendeeDeposit of this escrow, read from the chain (so real
        RSVPs count, not only the simulated attendees), ascending by attendee:
        list of (deposit address, attendee, checked_in, refunded)."""
        escrow = self.need("escrow", "setup")
        res = self.rpc.call("getProgramAccounts", [str(ESCROW), {
            "encoding": "base64", "commitment": "confirmed",
            "filters": [{"dataSize": 96}, {"memcmp": {"offset": 34, "bytes": escrow}}]}])
        out = []
        for a in res:
            d = base64.b64decode(a["account"]["data"][0])
            out.append((Pubkey.from_string(a["pubkey"]), Pubkey.from_bytes(d[2:34]), d[82] == 1, d[83] == 1))
        return sorted(out, key=lambda r: bytes(r[1]))

    def sorted_deposits(self):
        # Ascending by attendee address bytes (the program checks the order).
        return [r[0] for r in self.chain_deposits()]

    def rsvps(self):
        rows = self.chain_deposits()
        print(f"{len(rows)} deposits in escrow {self.state['escrow']}:")
        for dep, who, came, refunded in rows:
            print(f"  {who}  {'checked in' if came else 'not checked in'}{'  (refunded)' if refunded else ''}")

    def resolve(self):
        p = self.payer
        market = Pubkey.from_string(self.need("market", "market"))
        escrow = Pubkey.from_string(self.state["escrow"])
        event_end = self.state["event_end"]
        while True:
            now = self.rpc.chain_time()
            if now > event_end:
                break
            print(f"  waiting for event_end on the chain clock: {event_end - now + 1} s")
            time.sleep(min(15, event_end - now + 2))
        metas = [AccountMeta(market, False, True), AccountMeta(escrow, False, False)]
        metas += [AccountMeta(d, False, False) for d in self.sorted_deposits()]
        self.rpc.send([Instruction(TURNOUT, bytes([2]), metas)], p, [p], f"resolve ({len(metas) - 2} deposit accounts)")
        self.status()

    def claim(self):
        market = Pubkey.from_string(self.need("market", "market"))
        mint = Pubkey.from_string(self.state["mint"])
        for name, _, _ in self.bets():
            b = self.kp(name)
            ta = self.state["wallets"][name]["ta"]
            before = self.token_balance(ta)
            ix = Instruction(TURNOUT, bytes([4]), [
                AccountMeta(b.pubkey(), True, True), AccountMeta(market, False, False),
                AccountMeta(position_pda(market, b.pubkey()), False, True), AccountMeta(mint, False, False),
                AccountMeta(Pubkey.from_string(ta), False, True),
                AccountMeta(vault_pda(market), False, True), AccountMeta(TOKEN, False, False)])
            try:
                self.rpc.send([ix], b, [b], f"claim {name}")
                got = self.token_balance(ta) - before
                print(f"    {name} received {got / UNIT:g} {self.sym}")
            except TxError as e:
                code = e.custom_code()
                if code == 121:
                    print(f"  claim {name}: refused, NothingToClaim (121 = 0x79), as expected for the losing side")
                elif code == 115:
                    print(f"  claim {name}: refused, AlreadyClaimed (115)")
                else:
                    raise
        self.status()

    def fund(self):
        """Give an outside wallet (e.g. the presenter's Phantom) this run's
        TEST tokens and a little devnet SOL, so it can bet from the page.
        Only a public address is needed; the wallet keeps its own key."""
        if not self.args.to:
            sys.exit("fund needs --to <wallet public address>")
        who = Pubkey.from_string(self.args.to)
        mint = Pubkey.from_string(self.need("mint", "setup"))
        p = self.payer
        funded = self.state.setdefault("funded", {})
        if str(who) in funded:
            print(f"already funded in this run{': token account ' + funded[str(who)] if funded[str(who)] else ''}")
        else:
            tokens = self.args.tokens if self.args.tokens is not None else self.profile["fund"]
            ixs = [transfer(TransferParams(from_pubkey=p.pubkey(), to_pubkey=who,
                                           lamports=int(self.args.sol * 1e9)))]
            signers = [p]
            ta = None
            if tokens:
                holder = Keypair()
                ixs += self.new_token_account(who, mint, holder)
                ixs.append(self.give_tokens(mint, holder.pubkey(), tokens * UNIT))
                signers.append(holder)
                ta = holder.pubkey()
            self.rpc.send(ixs, p, signers, f"fund {who}: {tokens} {self.sym} + {self.args.sol} SOL")
            funded[str(who)] = str(ta) if ta else ""
            self.save()
        if not funded[str(who)]:
            print(f"  {who} got {self.args.sol} devnet SOL; devnet USDC: https://faucet.circle.com (Solana Devnet)")
            print(f"  {self.link(who)}")
            return
        ta = Pubkey.from_string(funded[str(who)])
        print(f"  {who} holds {self.token_balance(str(ta)) / UNIT:g} {self.sym} in this demo's account (mint {mint})")
        if self.state.get("token") == "usdc":
            print("  more devnet USDC for this wallet: https://faucet.circle.com (Solana Devnet)")
        print(f"  {self.link(who)}")

    # ---- attack: try to cheat, on chain, and show each attempt refused

    def attempt(self, label, ixs, signer, expected):
        """Send an attack; it must fail on chain with exactly `expected`
        (a custom code, or a runtime error name such as "IllegalOwner")."""
        try:
            sig = self.rpc.send(ixs, signer, [signer], label, on_chain_failure=True)
        except TxError as e:
            got = e.custom_code()
            got = got if got is not None else (e.err.get("InstructionError", [None, None])[1]
                                               if isinstance(e.err, dict) else e.err)
            want_name = ERRORS.get(expected, expected) if isinstance(expected, int) else expected
            got_name = ERRORS.get(got, got) if isinstance(got, int) else got
            where = self.link(e.sig, "tx") if e.sig else "(refused before landing)"
            if got != expected:
                sys.exit(f"  {label}: refused, but with {got_name}, expected {want_name}\n  {where}")
            print(f"  REFUSED  {label}: {got_name}\n           {where}")
            return
        sys.exit(f"  !!! {label} SUCCEEDED ({sig}): a guard is missing")

    def attack(self):
        market = Pubkey.from_string(self.need("market", "market"))
        escrow = Pubkey.from_string(self.state["escrow"])
        mint = Pubkey.from_string(self.state["mint"])
        d = self.rpc.account(market)
        status = d[172]
        now = self.rpc.chain_time()
        close_ts, event_end = self.state["close_ts"], self.state["event_end"]
        deps = self.sorted_deposits()
        p = self.payer

        def resolve_ix(accounts):
            metas = [AccountMeta(market, False, True), AccountMeta(escrow, False, False)]
            return Instruction(TURNOUT, bytes([2]), metas + [AccountMeta(a, False, False) for a in accounts])

        def bet_ix(name, side, amount):
            b = self.kp(name)
            ta = Pubkey.from_string(self.state["wallets"][name]["ta"])
            return b, Instruction(TURNOUT, bytes([1, side]) + struct.pack("<Q", amount), [
                AccountMeta(b.pubkey(), True, True), AccountMeta(market, False, True),
                AccountMeta(escrow, False, False), AccountMeta(position_pda(market, b.pubkey()), False, True),
                AccountMeta(mint, False, False), AccountMeta(ta, False, True),
                AccountMeta(vault_pda(market), False, True), AccountMeta(RENT, False, False),
                AccountMeta(TOKEN, False, False), AccountMeta(SYSTEM, False, False)])

        print(f"chain now {now}; betting closed at {close_ts}; event_end {event_end};"
              f" market {STATUS.get(status, status)}")
        tried = 0
        if status == 0 and now >= close_ts:
            b, ix = bet_ix("bettor-no-1", 0, 5 * UNIT)
            self.attempt("late bet after betting closed", [ix], b, 102)
            tried += 1
        if status == 0 and now <= event_end:
            self.attempt("resolve before the event ended", [resolve_ix(deps)], p, 107)
            tried += 1
        if status == 0 and now > event_end:
            absent = [dep for dep, _, came, _ in self.chain_deposits() if not came]
            if not absent:
                sys.exit("everyone is checked in: there is no no-show to hide")
            no_show = absent[0]
            hidden = [x for x in deps if x != no_show]
            self.attempt("resolve hiding the no-show (5 of 6 accounts)", [resolve_ix(hidden)], p, 112)
            dup = list(hidden)
            dup.insert(1, hidden[0])
            self.attempt("resolve passing one deposit twice", [resolve_ix(dup)], p, 111)
            fake = [Pubkey.from_string(self.state["escrow_vault"]) if x == no_show else x for x in deps]
            self.attempt("resolve with a fake deposit (an account the escrow does not own)",
                         [resolve_ix(fake)], p, "IllegalOwner")
            tried += 3
        if status in (1, 2):
            self.attempt("resolve a second time", [resolve_ix(deps)], p, 103)
            winner = next(n for n, side, _ in self.bets() if side == (1 if status == 1 else 0))
            b = self.kp(winner)
            ta = Pubkey.from_string(self.state["wallets"][winner]["ta"])
            ix = Instruction(TURNOUT, bytes([4]), [
                AccountMeta(b.pubkey(), True, True), AccountMeta(market, False, False),
                AccountMeta(position_pda(market, b.pubkey()), False, True), AccountMeta(mint, False, False),
                AccountMeta(ta, False, True), AccountMeta(vault_pda(market), False, True),
                AccountMeta(TOKEN, False, False)])
            self.attempt(f"{winner} claims twice", [ix], b, 115)
            tried += 2
        if not tried:
            print("nothing to try at this point in the timeline")
        else:
            print(f"{tried} attempts, all refused on chain")

    def status(self):
        market = Pubkey.from_string(self.need("market", "market"))
        d = self.rpc.account(market)
        if d is None or len(d) != MARKET_LEN:
            sys.exit(f"market account missing or wrong size ({None if d is None else len(d)})")
        threshold, close_ts, event_end, deadline, yes, no = struct.unpack_from("<HqqqQQ", d, 130)
        status = d[172]
        count, checked = struct.unpack_from("<II", d, 181)
        print(f"market {market}")
        print(f"  question: at least {threshold / 100:g}% of depositors check in")
        print(f"  status: {STATUS.get(status, status)}   close_ts {close_ts}   event_end {event_end}"
              f"   resolve by {deadline}   chain now {self.rpc.chain_time()}")
        print(f"  pools: Yes {yes / UNIT:g}, No {no / UNIT:g} {self.sym}")
        if yes + no:
            print(f"  implied Yes probability (pool ratio): {100 * yes / (yes + no):.0f}%")
        if status in (1, 2) or count:
            print(f"  turnout counted: {checked} of {count}"
                  + (f" = {100 * checked / count:.0f}%" if count else ""))
        print(f"  vault holds {self.token_balance(str(vault_pda(market))) / UNIT:g} {self.sym}")
        print(f"  {self.link(market)}")
        if "payer_start_lamports" in self.state:
            spent = self.state["payer_start_lamports"] - self.rpc.lamports(self.payer.pubkey())
            print(f"  payer spent so far: {spent / 1e9:.4f} SOL")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("phase", choices=["setup", "event", "market", "fund", "checkin", "rsvps", "close-rsvps", "attack", "resolve", "claim", "status"])
    # TURNOUT_RPC lets the organizer use a private devnet RPC (e.g. Helius) from
    # their own machine; the key stays in their shell, never in the repo or page.
    ap.add_argument("--rpc", default=os.environ.get("TURNOUT_RPC", "https://api.devnet.solana.com"))
    ap.add_argument("--payer", default="~/.config/bethere-turnout/payer.json")
    ap.add_argument("--out", default="~/.config/bethere-turnout/demo/")
    ap.add_argument("--minutes", type=int, default=12, help="setup: event ends this many minutes from now")
    ap.add_argument("--close-before", type=int, default=300,
                    help="market: betting closes this many seconds before event_end")
    ap.add_argument("--to", help="fund: the wallet's public address")
    ap.add_argument("--end", help='event: when the event ends, local time "YYYY-MM-DD HH:MM"')
    ap.add_argument("--no-bets", action="store_true", help="market: do not place the three demo bets")
    ap.add_argument("--attendee", help="checkin: comma-separated wallet addresses to check in (real RSVPs)")
    ap.add_argument("--tokens", type=int, default=None,
                    help="fund: tokens to give (default 100 TEST, or 0 devnet USDC: visitors use the Circle faucet)")
    ap.add_argument("--token", choices=["test", "usdc"], default="test",
                    help="setup: a fresh TEST mint, or Circle devnet USDC (needs USDC in the payer)")
    ap.add_argument("--sol", type=float, default=0.2, help="fund: devnet SOL to send")
    args = ap.parse_args()
    if "mainnet" in args.rpc:
        sys.exit("refusing: devnet or localnet only")
    demo = Demo(args)
    try:
        getattr(demo, args.phase.replace("-", "_"))()
    except TxError as e:
        code = e.custom_code()
        name = ERRORS.get(code, "") if code is not None else ""
        print(f"TRANSACTION FAILED: {e.err} {name}", file=sys.stderr)
        for line in e.logs:
            print(f"  {line}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
