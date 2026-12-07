// BeThere Turnout Markets: local demo page (devnet). No build step.
// Reads the market and the escrow's deposit accounts straight from the RPC,
// and sends bet / resolve / claim through a Wallet Standard wallet.
import {
  Connection, PublicKey, Transaction, TransactionInstruction, SystemProgram, SYSVAR_RENT_PUBKEY,
  SYSVAR_INSTRUCTIONS_PUBKEY,
} from "https://esm.sh/@solana/web3.js@1.99.0";
import { getWallets } from "https://esm.sh/@wallet-standard/app@1.1.1";
import bs58 from "https://esm.sh/bs58@6.0.0";
import { Buffer } from "https://esm.sh/buffer@6.0.3";

const TURNOUT = new PublicKey("6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX");
const ESCROW_PROGRAM = new PublicKey("C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T");
const TOKEN = new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const UNIT = 1_000_000; // both TEST and devnet USDC have 6 decimals
// Circle's devnet USDC: anyone can get it at faucet.circle.com (no value).
const USDC_DEVNET = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
// The token's name, from the market's mint: Circle devnet USDC, or the
// TEST mint a demo run created.
const sym = () => (market && market.mint.toBase58() === USDC_DEVNET ? "USDC" : "TEST");
const isUsdc = () => sym() === "USDC";
const MARKET_LEN = 255;
const DEPOSIT_LEN = 96;
const STATUS = { 0: "Open", 1: "ResolvedYes", 2: "ResolvedNo", 3: "Void" };
// Same table as scripts/demo.py ERRORS (src/errors.rs, codes from 100).
const ERRORS = {
  100: "InvalidThreshold", 101: "InvalidCloseTime", 102: "BettingClosed", 103: "MarketNotOpen",
  104: "InvalidAmount", 105: "InvalidSide", 106: "OrganizerCannotBet", 107: "EventNotEnded",
  108: "ResolveWindowClosed", 109: "WrongEvent", 110: "WrongDepositAddress",
  111: "DuplicateOrUnordered", 112: "DepositorCountMismatch", 113: "InconsistentEscrow",
  114: "NotSettled", 115: "AlreadyClaimed", 116: "VoidNotAllowed", 117: "MarketMismatch",
  118: "MintMismatch", 119: "VaultMismatch", 120: "Overflow", 121: "NothingToClaim",
  122: "VersionMismatch",
};

const params = new URLSearchParams(location.search);
const RPC = params.get("rpc") || "https://api.devnet.solana.com";
if (RPC.includes("mainnet")) throw new Error("devnet or localnet only");
const CHAIN = RPC.includes("devnet") ? "solana:devnet" : "solana:localnet";
const connection = new Connection(RPC, "confirmed");
const $ = (id) => document.getElementById(id);

function explorer(kind, key) {
  const q = RPC.includes("devnet") ? "cluster=devnet"
    : "cluster=custom&customUrl=" + encodeURIComponent(RPC);
  return `https://explorer.solana.com/${kind}/${key}?${q}`;
}

// ---------------------------------------------------------------- decoding

function decodeMarket(d) {
  if (d.length !== MARKET_LEN || d[0] !== 1) throw new Error(`not a market account (${d.length} bytes)`);
  const v = new DataView(d.buffer, d.byteOffset, d.byteLength);
  return {
    escrow: new PublicKey(d.slice(34, 66)),
    mint: new PublicKey(d.slice(66, 98)),
    vault: new PublicKey(d.slice(98, 130)),
    threshold: v.getUint16(130, true),
    closeTs: Number(v.getBigInt64(132, true)),
    eventEnd: Number(v.getBigInt64(140, true)),
    deadline: Number(v.getBigInt64(148, true)),
    yes: Number(v.getBigUint64(156, true)),
    no: Number(v.getBigUint64(164, true)),
    status: d[172],
    tallyCount: v.getUint32(181, true),
    tallyChecked: v.getUint32(185, true),
  };
}

// bethere-escrow EventEscrow (192 bytes): disc 1, version, organizer @2,
// event_id @34, deposit_mint @42, vault @74, deposit_amount @106,
// event_end @114, refund_deadline @122, totals @130.., is_active @154.
function decodeEscrow(d) {
  const v = new DataView(d.buffer, d.byteOffset, d.byteLength);
  return {
    eventId: v.getBigUint64(34, true),
    mint: new PublicKey(d.slice(42, 74)),
    vault: new PublicKey(d.slice(74, 106)),
    depositAmount: Number(v.getBigUint64(106, true)),
    eventEnd: Number(v.getBigInt64(114, true)),
    active: d[154] === 1,
  };
}

function decodeDeposit(pubkey, d) {
  // bethere-escrow AttendeeDeposit: disc 2, version, attendee @2, event @34,
  // amount @66, deposited_at @74, checked_in @82, refunded @83, bump @84.
  return { pubkey, attendee: d.slice(2, 34), checkedIn: d[82] === 1, refunded: d[83] === 1 };
}

function decodePosition(d) {
  const v = new DataView(d.buffer, d.byteOffset, d.byteLength);
  return { yes: Number(v.getBigUint64(66, true)), no: Number(v.getBigUint64(74, true)), claimed: d[82] === 1 };
}

const fmt = (n) => (n / UNIT).toLocaleString(undefined, { maximumFractionDigits: 2 });
const pct = (a, b) => (b ? Math.round((100 * a) / b) : 0);

function byteCompare(a, b) {
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return a[i] - b[i];
  return 0;
}

// ---------------------------------------------------------------- state

let marketKey = null;
let market = null;
let deposits = [];
let escrow = null; // the event's EventEscrow, decoded
let depositReturned = false; // set after this wallet's refund confirms
let chainNow = null;
let chainFetchedAt = 0; // local seconds when chainNow was read
let wallet = null;
let account = null;
let position = null; // this wallet's Position, if any
let balance = 0;     // this wallet's token balance (base units)
let sol = 0;         // this wallet's SOL
let busy = false;    // a transaction is in flight

// The chain clock, advanced by local time between RPC refreshes (15 s), so
// countdowns tick every second but phase changes follow the chain.
function nowChain() {
  if (chainNow === null) return Math.floor(Date.now() / 1000);
  return chainNow + Math.floor(Date.now() / 1000 - chainFetchedAt);
}

const pda = (seeds) => PublicKey.findProgramAddressSync(seeds, TURNOUT)[0];
const vaultPda = (m) => pda([Buffer.from("vault"), m.toBuffer()]);
const positionPda = (m, who) => pda([Buffer.from("position"), m.toBuffer(), who.toBuffer()]);

// One refresh = a few RPC calls, not a burst: the public devnet RPC answers
// bursts with 429. Market, escrow, the chain clock (Clock sysvar) and this
// wallet's position and SOL come back in one getMultipleAccountsInfo.
const CLOCK = new PublicKey("SysvarC1ock11111111111111111111111111111111");
let lastPositionKey = "";

async function load() {
  // No ?market= in the link: open the featured market (featured.json, set
  // when the page is published).
  if (!marketKey) {
    let raw = params.get("market");
    if (!raw) {
      const f = await fetch("featured.json", { cache: "no-store" }).then((r) => (r.ok ? r.json() : {})).catch(() => ({}));
      raw = f.market;
      if (f.about) { $("about").textContent = f.about; $("about").hidden = false; }
    }
    if (!raw) {
      $("question").textContent = "Add ?market=<market address> to the URL";
      return;
    }
    marketKey = new PublicKey(raw);
  }
  const first = await connection.getMultipleAccountsInfo([marketKey, CLOCK]);
  if (!first[0]) throw new Error("market account not found on this cluster");
  market = decodeMarket(first[0].data);
  // Clock sysvar: slot u64, epoch_start_timestamp i64, epoch u64,
  // leader_schedule_epoch u64, unix_timestamp i64 @32.
  chainNow = Number(new DataView(first[1].data.buffer, first[1].data.byteOffset).getBigInt64(32, true));
  chainFetchedAt = Date.now() / 1000;
  const keys = [market.escrow];
  if (account) keys.push(positionPda(marketKey, me()), me());
  const [list, more] = await Promise.all([
    connection.getProgramAccounts(ESCROW_PROGRAM, {
      filters: [{ dataSize: DEPOSIT_LEN }, { memcmp: { offset: 34, bytes: market.escrow.toBase58() } }],
    }),
    connection.getMultipleAccountsInfo(keys),
  ]);
  deposits = list.map((a) => decodeDeposit(a.pubkey, a.account.data))
    .sort((a, b) => byteCompare(a.attendee, b.attendee));
  escrow = more[0] ? decodeEscrow(more[0].data) : null;
  if (account) {
    position = more[1] ? decodePosition(more[1].data) : null;
    sol = (more[2]?.lamports ?? 0) / 1e9;
  }
  render();
  if (account) await renderPosition();
}

function when(ts) {
  const d = new Date(ts * 1000);
  const left = ts - nowChain();
  const rel = left > 0 ? `in ${dur(left)}` : `${dur(-left)} ago`;
  return `${d.toLocaleString()} (${rel})`;
}

function dur(s) {
  if (s < 90) return `${s}s`;
  if (s < 5400) return `${Math.round(s / 60)} min`;
  if (s < 172800) return `${Math.round(s / 3600)} h`;
  return `${Math.round(s / 86400)} days`;
}

function render() {
  const m = market;
  const status = STATUS[m.status] ?? String(m.status);
  $("stake-label").textContent = `Stake (${sym()})`;
  $("question").textContent = `Will at least ${m.threshold / 100}% of depositors check in?`;
  const total = m.yes + m.no;
  const implied = total ? pct(m.yes, total) : null;
  $("forecast-pct").textContent = implied === null ? "no bets" : `${implied}% Yes`;
  $("forecast-bar").style.width = `${implied ?? 0}%`;
  $("pools").textContent = `Pools: Yes ${fmt(m.yes)} ${sym()} · No ${fmt(m.no)} ${sym()}`;

  // After settlement show the tally the program recorded; before, count live.
  const settled = m.status === 1 || m.status === 2;
  const n = settled ? m.tallyCount : deposits.length;
  const checked = settled ? m.tallyChecked : deposits.filter((d) => d.checkedIn).length;
  const tp = pct(checked, n);
  $("turnout-hint").textContent = settled
    ? "Counted on chain when the market resolved"
    : "Live from the escrow's deposit accounts";
  $("turnout-pct").textContent = n ? `${tp}%` : "–";
  $("turnout-bar").style.width = `${tp}%`;
  $("threshold-mark").style.left = `calc(${m.threshold / 100}% - 1px)`;
  $("threshold-mark").style.position = "absolute";
  $("turnout-bar").parentElement.appendChild($("threshold-mark"));
  const clears = checked * 10000 >= m.threshold * n;
  $("turnout-text").textContent = n
    ? `Checked in ${checked} of ${n} (${tp}%): ${clears ? "clears" : "below"} the ${m.threshold / 100}% line`
    : "No deposits yet";

  $("outcome").textContent = settled
    ? `Settled: ${status === "ResolvedYes" ? "Yes" : "No"}, ${checked} of ${n} checked in. Winners claim stake plus a pro-rata share of the losing pool.`
    : m.status === 3
      ? "Void: nobody resolved in time, every stake is refunded."
      : "";

  $("link-program").href = explorer("address", TURNOUT.toBase58());
  $("link-escrow").href = explorer("address", ESCROW_PROGRAM.toBase58());
  const lm = $("link-market");
  lm.textContent = marketKey.toBase58();
  lm.href = explorer("address", marketKey.toBase58());
  renderPhase();
}

// ---------------------------------------------------------------- phase

// Where the market is in its life, from its status and the chain clock.
// The program enforces the same boundaries; the page only mirrors them so
// the one action that can succeed is the one offered.
function phaseOf(m, now) {
  if (m.status === 1 || m.status === 2) return "settled";
  if (m.status === 3) return "void";
  if (now < m.closeTs) return "betting";
  if (now <= m.eventEnd) return "event";
  if (now <= m.deadline) return "settle";
  return "expired";
}

const STEPS = [
  ["betting", "1 · Betting open"],
  ["event", "2 · Event running"],
  ["settle", "3 · Settle"],
  ["claim", "4 · Claim"],
];

function hhmm(ts) {
  return new Date(ts * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function phaseLine(ph, m, now) {
  switch (ph) {
    case "betting": return `Betting is open: ${dur(m.closeTs - now)} left (closes ${hhmm(m.closeTs)}).`;
    case "event": return `Betting closed at ${hhmm(m.closeTs)}. Waiting for the event to end at ${hhmm(m.eventEnd)} (${dur(m.eventEnd - now + 1)}); check-ins still count until then.`;
    case "settle": return `The event has ended. Anyone can resolve now (until ${new Date(m.deadline * 1000).toLocaleString()}).`;
    case "expired": return "Nobody resolved in time. Anyone can void the market; then every stake is refunded.";
    case "settled": return `Settled: ${m.status === 1 ? "Yes" : "No"}. Winners can claim.`;
    case "void": return "Void: every stake can be claimed back.";
    default: return "";
  }
}

// Same arithmetic as src/math.rs payout(): winners get stake + pro-rata share
// of the losing pool (rounded down); void or a one-sided market refunds all.
function payoutOf(m, p) {
  const Y = BigInt(m.yes), N = BigInt(m.no), y = BigInt(p.yes), n = BigInt(p.no);
  if (m.status === 3 || Y === 0n || N === 0n) return y + n;
  if (m.status === 1) return y === 0n ? 0n : y + (y * N) / Y;
  if (m.status === 2) return n === 0n ? 0n : n + (n * Y) / N;
  return 0n;
}

// What resolve would decide right now, from the live deposit accounts:
// checked_in * 10000 >= threshold * count (count 0 = void). Same rule as
// src/math.rs outcome(); used only to decide what the page offers.
function predictedStatus() {
  const n = deposits.length;
  if (!n) return 3;
  const c = deposits.filter((d) => d.checkedIn).length;
  return c * 10000 >= market.threshold * n ? 1 : 2;
}

function renderPhase() {
  if (!market) return;
  const now = nowChain();
  const ph = phaseOf(market, now);
  const current = ph === "settled" || ph === "void" ? "claim" : ph === "expired" ? "settle" : ph;
  const strip = $("phase-strip");
  strip.textContent = "";
  let passed = true;
  for (const [key, label] of STEPS) {
    const li = document.createElement("li");
    li.textContent = label;
    if (key === current) { li.className = "now"; passed = false; } else if (passed) li.className = "done";
    strip.appendChild(li);
  }
  $("phase-line").textContent = phaseLine(ph, market, now);
  // The badge follows the phase, not the raw program status: "Open" after
  // betting has closed would read as "you can still bet".
  const badge = {
    betting: ["Betting open", "open"], event: ["Betting closed", ""], settle: ["Ready to settle", "open"],
    expired: ["Not resolved in time", ""], settled: [market.status === 1 ? "Settled: Yes" : "Settled: No", market.status === 1 ? "yes" : "no"],
    void: ["Void", ""],
  }[ph];
  const pill = $("status-pill");
  pill.textContent = badge[0];
  pill.className = "pill " + badge[1];
  $("t-close").textContent = when(market.closeTs);
  $("t-end").textContent = when(market.eventEnd);
  $("t-deadline").textContent = when(market.deadline);
  applyButtons(ph);
}

function show(id, on) { $(id).hidden = !on; }

function applyButtons(ph) {
  const betting = ph === "betting";
  for (const id of ["bet-yes", "bet-no", "amount"]) $(id).disabled = busy || !betting;
  show("bet-row", betting);
  // Settle & claim: one transaction with resolve + claim, offered when this
  // wallet would receive something (a losing claim would fail and undo the
  // resolve too). Legacy transactions fit about 25 deposit accounts.
  let settleClaim = false;
  if (ph === "settle" && position && !position.claimed && deposits.length <= 25) {
    settleClaim = payoutOf({ ...market, status: predictedStatus() }, position) > 0n;
  }
  show("settle-claim", settleClaim);
  $("settle-claim").disabled = busy;
  show("resolve", ph === "settle" && !settleClaim);
  $("resolve").disabled = busy;
  show("void", ph === "expired");
  $("void").disabled = busy;
  const canClaimPhase = ph === "settled" || ph === "void";
  let claimable = 0n;
  let note = "";
  if (canClaimPhase && position) {
    claimable = position.claimed ? 0n : payoutOf(market, position);
    note = position.claimed ? "Already claimed."
      : claimable > 0n ? `You can claim ${fmt(Number(claimable))} ${sym()}.`
      : "Nothing to claim: your side lost.";
  } else if (canClaimPhase) {
    note = "This wallet did not bet on this market.";
  }
  show("claim", canClaimPhase && claimable > 0n);
  $("claim").disabled = busy;
  $("claim-note").textContent = note;
  const waiting = { event: "Nothing to do until the event ends.", betting: "" }[ph];
  $("wait-note").textContent = waiting ?? "";
  renderRsvp(ph);
}

// ---------------------------------------------------------------- RSVP

// A real event: people RSVP by depositing into the BeThere escrow and get it
// back after the event. The refund is offered only once the market has
// settled: the escrow closes the deposit account on refund, and resolve needs
// every deposit account to count.
function myDeposit() {
  if (!account) return null;
  const mine = me().toBytes();
  return deposits.find((d) => byteCompare(d.attendee, mine) === 0) || null;
}

function renderRsvp(ph) {
  const box = $("rsvp-box");
  if (!account || !escrow) { box.hidden = true; return; }
  box.hidden = false;
  const d = myDeposit();
  const amt = `${fmt(escrow.depositAmount)} ${sym()}`;
  const settled = ph === "settled" || ph === "void";
  const ended = nowChain() > escrow.eventEnd;
  let text = "";
  show("rsvp", false);
  show("refund", false);
  if (depositReturned) {
    text = `Deposit returned (${amt}). Thanks for coming.`;
  } else if (d) {
    text = `You RSVP'd with a ${amt} deposit. Checked in: ${d.checkedIn ? "yes" : "not yet"}.`;
    if (d.refunded) text += " Deposit returned.";
    else if (settled) { show("refund", true); text += " The market is settled: take your deposit back."; }
    else if (ended) text += " You can take your deposit back once the market is settled.";
  } else if (escrow.active && ph === "betting") {
    text = `Coming to this event? RSVP by depositing ${amt} into the BeThere escrow; you get it back after the event.`;
    show("rsvp", true);
  } else {
    text = "RSVPs for this event are closed.";
  }
  $("rsvp").disabled = busy;
  $("refund").disabled = busy;
  $("rsvp-text").textContent = text;
}

async function rsvp() {
  const ta = await tokenAccount();
  if (!ta) throw new Error(`this wallet has no ${sym()} yet (see the note above)`);
  if (escrow.depositAmount > balance) throw new Error(`not enough ${sym()}: the deposit is ${fmt(escrow.depositAmount)}`);
  const dep = PublicKey.findProgramAddressSync([Buffer.from("deposit"), market.escrow.toBuffer(), me().toBuffer()], ESCROW_PROGRAM)[0];
  const data = Buffer.alloc(9);
  data[0] = 1;
  data.writeBigUInt64LE(escrow.eventId, 1);
  const keys = [
    { pubkey: me(), isSigner: true, isWritable: true },
    { pubkey: market.escrow, isSigner: false, isWritable: true },
    { pubkey: escrow.mint, isSigner: false, isWritable: false },
    { pubkey: dep, isSigner: false, isWritable: true },
    { pubkey: ta, isSigner: false, isWritable: true },
    { pubkey: escrow.vault, isSigner: false, isWritable: true },
    { pubkey: SYSVAR_RENT_PUBKEY, isSigner: false, isWritable: false },
    { pubkey: TOKEN, isSigner: false, isWritable: false },
    { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
  ];
  return send([new TransactionInstruction({ programId: ESCROW_PROGRAM, keys, data })], `RSVP (${fmt(escrow.depositAmount)} ${sym()} deposit)`);
}

async function refund() {
  // The escrow requires refund + close_deposit in the same transaction.
  const ta = await tokenAccount();
  if (!ta) throw new Error(`this wallet has no ${sym()} account to receive the deposit`);
  const dep = PublicKey.findProgramAddressSync([Buffer.from("deposit"), market.escrow.toBuffer(), me().toBuffer()], ESCROW_PROGRAM)[0];
  const id = Buffer.alloc(8);
  id.writeBigUInt64LE(escrow.eventId);
  const refundIx = new TransactionInstruction({
    programId: ESCROW_PROGRAM,
    data: Buffer.concat([Buffer.from([3]), id]),
    keys: [
      { pubkey: me(), isSigner: true, isWritable: true },
      { pubkey: market.escrow, isSigner: false, isWritable: true },
      { pubkey: escrow.mint, isSigner: false, isWritable: false },
      { pubkey: dep, isSigner: false, isWritable: true },
      { pubkey: ta, isSigner: false, isWritable: true },
      { pubkey: escrow.vault, isSigner: false, isWritable: true },
      { pubkey: SYSVAR_INSTRUCTIONS_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: SYSVAR_RENT_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: TOKEN, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
  });
  const closeIx = new TransactionInstruction({
    programId: ESCROW_PROGRAM,
    data: Buffer.concat([Buffer.from([7]), id]),
    keys: [
      { pubkey: me(), isSigner: true, isWritable: true },
      { pubkey: market.escrow, isSigner: false, isWritable: false },
      { pubkey: dep, isSigner: false, isWritable: true },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
  });
  const sig = await send([refundIx, closeIx], "Take my deposit back");
  depositReturned = true;
  renderPhase();
  return sig;
}

// ---------------------------------------------------------------- wallet

const walletsApi = getWallets();

function usable(w) {
  return w.features["standard:connect"]
    && (w.features["solana:signAndSendTransaction"] || w.features["solana:signTransaction"])
    && (w.chains || []).some((c) => c.startsWith("solana:"));
}

function renderWallets() {
  const list = $("wallet-list");
  list.textContent = "";
  const ws = walletsApi.get().filter(usable);
  if (!ws.length) {
    list.textContent = "No Solana wallet found. Install Phantom or Solflare and set it to devnet.";
    return;
  }
  for (const w of ws) {
    const b = document.createElement("button");
    b.textContent = `Connect ${w.name}`;
    b.onclick = () => connect(w).catch(showError);
    list.appendChild(b);
  }
}
walletsApi.on("register", renderWallets);
walletsApi.on("unregister", renderWallets);

async function connect(w) {
  const { accounts } = await w.features["standard:connect"].connect();
  if (!accounts.length) throw new Error("the wallet returned no account");
  wallet = w;
  account = accounts[0];
  $("wallet-addr").textContent = `${w.name}: ${account.address}`;
  $("wallet-list").hidden = true;
  $("wallet-actions").hidden = false;
  await load();
}

function me() {
  return new PublicKey(account.address);
}

async function tokenAccount() {
  // A wallet can hold several accounts of the same mint (e.g. its own USDC
  // account from the Circle faucet plus one the demo created): use the
  // fullest one.
  const r = await connection.getParsedTokenAccountsByOwner(me(), { mint: market.mint });
  if (!r.value.length) { balance = 0; return null; }
  const amt = (a) => BigInt(a.account.data.parsed.info.tokenAmount.amount);
  const best = r.value.reduce((x, a) => (amt(a) > amt(x) ? a : x));
  balance = Number(amt(best));
  return best.pubkey;
}

async function renderPosition() {
  const ta = await tokenAccount(); // also sets `balance`
  let html = ta ? `Balance: ${fmt(balance)} ${sym()} · ${sol.toFixed(3)} SOL.` : `This wallet has no ${sym()} yet.`;
  if (!ta && isUsdc()) {
    html += ` Get free devnet USDC at <a href="https://faucet.circle.com" target="_blank" rel="noopener">faucet.circle.com</a>`
      + " (choose <strong>Solana Devnet</strong>, paste your address), then reload.";
  } else if (!ta) {
    html += " Each demo run has its own TEST token; run new_demo.sh (or demo.py fund) with this wallet's address.";
  }
  if (sol < 0.01) {
    html += ` You also need a little devnet SOL for fees: <a href="https://faucet.solana.com" target="_blank" rel="noopener">faucet.solana.com</a>.`;
  }
  $("position").innerHTML = html;
  renderStakeSummary();
  // Re-read the history only when the position changed (or on first load).
  const key = position ? `${position.yes}/${position.no}/${position.claimed}` : "none";
  if (key !== lastPositionKey) {
    lastPositionKey = key;
    await renderHistory(positionPda(marketKey, me()));
  }
  renderPhase();
}

// Total stake and what it would pay under each outcome at the current pools
// (pools still move while betting is open). Same arithmetic as payoutOf().
function renderStakeSummary() {
  const box = $("stake-summary");
  if (!position || (position.yes === 0 && position.no === 0)) {
    box.textContent = "You have not bet on this market yet.";
    return;
  }
  const ifYes = payoutOf({ ...market, status: 1 }, position);
  const ifNo = payoutOf({ ...market, status: 2 }, position);
  const open = market.status === 0;
  box.innerHTML = `Your stake: <strong>Yes ${fmt(position.yes)}</strong> · <strong>No ${fmt(position.no)}</strong> ${sym()}`
    + `<br>${open ? "At the current pools, you would receive" : "Payout"}: `
    + `<strong>${fmt(Number(ifYes))} ${sym()} if Yes wins</strong>, <strong>${fmt(Number(ifNo))} ${sym()} if No wins</strong>`
    + (open ? " (changes as others bet)" : "")
    + (position.claimed ? ". Claimed." : ".");
}

// Every transaction that touched this wallet's position account: bets and the
// claim, read back from the chain. Rows already read are kept in `history`,
// so a refresh only fetches new signatures, one at a time (the public devnet
// RPC rate-limits bursts). A failed read keeps the old list and retries on the
// next refresh; it is never shown as a refused transaction.
const history = new Map(); // signature -> { t, what }

function describe(tx) {
  const keys = tx.transaction.message.accountKeys ?? tx.transaction.message.staticAccountKeys;
  for (const ix of tx.transaction.message.instructions) {
    if (!keys[ix.programIdIndex].equals(TURNOUT)) continue;
    const data = bs58.decode(ix.data);
    if (data[0] === 1) {
      const amount = Number(new DataView(data.buffer, data.byteOffset).getBigUint64(2, true));
      return `Bet ${data[1] ? "Yes" : "No"} ${fmt(amount)} ${sym()}`;
    }
    if (data[0] === 4) return "Claim";
  }
  return null;
}

async function renderHistory(posKey) {
  try {
    const sigs = await connection.getSignaturesForAddress(posKey, { limit: 25 });
    for (const s of sigs) {
      if (history.has(s.signature) || s.err) continue;
      const tx = await connection.getTransaction(s.signature, { maxSupportedTransactionVersion: 0, commitment: "confirmed" });
      if (tx) history.set(s.signature, { t: s.blockTime, what: describe(tx) });
    }
  } catch (e) {
    console.warn("history refresh failed; will retry", e);
  }
  drawHistory();
}

function drawHistory() {
  const rows = [...history.entries()].filter(([, r]) => r.what)
    .sort((a, b) => (b[1].t || 0) - (a[1].t || 0));
  $("history").innerHTML = rows.map(([sig, r]) =>
    `<li><span class="muted">${r.t ? new Date(r.t * 1000).toLocaleTimeString() : ""}</span> ${r.what} · `
    + `<a href="${explorer("tx", sig)}" target="_blank" rel="noopener">${sig.slice(0, 8)}…</a></li>`).join("");
}

// ---------------------------------------------------------------- transactions

// The latest message stays on top; the previous few stay below it so a
// second action does not wipe out what happened before.
const activity = [];
function log(html, replaceLast = false) {
  if (replaceLast && activity.length) activity[0] = html; else activity.unshift(html);
  activity.length = Math.min(activity.length, 6);
  $("tx-log").innerHTML = activity.map((h, i) => `<div class="${i ? "older" : ""}">${h}</div>`).join("");
}

function showError(e) {
  console.warn(e);
  const text = String(e?.message || e);
  if (/reject|cancel|denied/i.test(text)) {
    log(`<span class="err">Cancelled in the wallet. If the wallet warned that the transaction would fail, check the phase above: the program would refuse it.</span>`);
    return;
  }
  const m = text.match(/custom program error: 0x([0-9a-f]+)/i) || text.match(/"Custom":\s*(\d+)/);
  let name = "";
  if (m) {
    const code = m[0].includes("0x") ? parseInt(m[1], 16) : Number(m[1]);
    name = ERRORS[code] ? `${ERRORS[code]} (${code})` : `custom error ${code}`;
  }
  log(`<span class="err">Refused${name ? ": " + name : ""}. ${escapeHtml(text.slice(0, 300))}</span>`);
}

function escapeHtml(s) {
  return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
}

async function send(ixs, label) {
  log(`${label}: waiting for the wallet…`);
  const tx = new Transaction().add(...ixs);
  tx.feePayer = me();
  const { blockhash, lastValidBlockHeight } = await connection.getLatestBlockhash("confirmed");
  tx.recentBlockhash = blockhash;
  const bytes = tx.serialize({ requireAllSignatures: false, verifySignatures: false });
  let sig;
  const sas = wallet.features["solana:signAndSendTransaction"];
  if (sas) {
    const [out] = await sas.signAndSendTransaction({ account, chain: CHAIN, transaction: bytes });
    sig = bs58.encode(out.signature);
  } else {
    const [out] = await wallet.features["solana:signTransaction"].signTransaction({ account, chain: CHAIN, transaction: bytes });
    sig = await connection.sendRawTransaction(out.signedTransaction);
  }
  log(`${label}: sent, confirming… <a href="${explorer("tx", sig)}" target="_blank" rel="noopener">${sig}</a>`, true);
  const res = await connection.confirmTransaction({ signature: sig, blockhash, lastValidBlockHeight }, "confirmed");
  if (res.value.err) {
    const err = JSON.stringify(res.value.err);
    const code = res.value.err?.InstructionError?.[1]?.Custom;
    throw new Error(`${label} failed on chain: ${code !== undefined ? `custom program error: 0x${code.toString(16)}` : err} (${sig})`);
  }
  log(`${label}: confirmed <a href="${explorer("tx", sig)}" target="_blank" rel="noopener">${sig}</a> · refreshing…`, true);
  window.lastSignature = sig;
  if (/^(Bet|Claim)/.test(label)) {
    history.set(sig, { t: Math.floor(Date.now() / 1000), what: label });
    drawHistory();
  }
  // The public devnet RPC rate-limits bursts (429); retry the refresh a few
  // times so the balance and stake shown are the ones after this transaction.
  for (const wait of [0, 2000, 5000, 10000]) {
    if (wait) await new Promise((r) => setTimeout(r, wait));
    try { await load(); break; } catch (e) { console.warn("refresh after send failed; retrying", e); }
  }
  log(`${label}: confirmed <a href="${explorer("tx", sig)}" target="_blank" rel="noopener">${sig}</a>`, true);
  return sig;
}

async function bet(side) {
  // Whole tokens only: the stake box steps by 1, so the arrows never produce
  // values like 4.000001.
  const whole = Number($("amount").value);
  if (!Number.isInteger(whole) || whole < 1) throw new Error(`enter a whole number of ${sym()}, 1 or more`);
  const amount = whole * UNIT;
  const ta = await tokenAccount();
  if (!ta) throw new Error(`this wallet has no ${sym()} yet (see the note above)`);
  if (amount > balance) throw new Error(`not enough ${sym()}: you have ${fmt(balance)}, the stake is ${fmt(amount)}`);
  const data = new Uint8Array(10);
  data[0] = 1;
  data[1] = side;
  new DataView(data.buffer).setBigUint64(2, BigInt(amount), true);
  const keys = [
    { pubkey: me(), isSigner: true, isWritable: true },
    { pubkey: marketKey, isSigner: false, isWritable: true },
    { pubkey: market.escrow, isSigner: false, isWritable: false },
    { pubkey: positionPda(marketKey, me()), isSigner: false, isWritable: true },
    { pubkey: market.mint, isSigner: false, isWritable: false },
    { pubkey: ta, isSigner: false, isWritable: true },
    { pubkey: vaultPda(marketKey), isSigner: false, isWritable: true },
    { pubkey: SYSVAR_RENT_PUBKEY, isSigner: false, isWritable: false },
    { pubkey: TOKEN, isSigner: false, isWritable: false },
    { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
  ];
  return send([new TransactionInstruction({ programId: TURNOUT, keys, data: Buffer.from(data) })],
    `Bet ${side ? "Yes" : "No"} ${fmt(amount)} ${sym()}`);
}

function resolveIx() {
  const keys = [
    { pubkey: marketKey, isSigner: false, isWritable: true },
    { pubkey: market.escrow, isSigner: false, isWritable: false },
    ...deposits.map((d) => ({ pubkey: d.pubkey, isSigner: false, isWritable: false })),
  ];
  return new TransactionInstruction({ programId: TURNOUT, keys, data: Buffer.from([2]) });
}

async function claimIx() {
  const ta = await tokenAccount();
  if (!ta) throw new Error(`this wallet has no ${sym()} token account`);
  const keys = [
    { pubkey: me(), isSigner: true, isWritable: true },
    { pubkey: marketKey, isSigner: false, isWritable: false },
    { pubkey: positionPda(marketKey, me()), isSigner: false, isWritable: true },
    { pubkey: market.mint, isSigner: false, isWritable: false },
    { pubkey: ta, isSigner: false, isWritable: true },
    { pubkey: vaultPda(marketKey), isSigner: false, isWritable: true },
    { pubkey: TOKEN, isSigner: false, isWritable: false },
  ];
  return new TransactionInstruction({ programId: TURNOUT, keys, data: Buffer.from([4]) });
}

async function settleAndClaim() {
  return send([resolveIx(), await claimIx()], "Settle & claim");
}

async function resolve() {
  // Every deposit account of the escrow, ascending by attendee bytes.
  const keys = [
    { pubkey: marketKey, isSigner: false, isWritable: true },
    { pubkey: market.escrow, isSigner: false, isWritable: false },
    ...deposits.map((d) => ({ pubkey: d.pubkey, isSigner: false, isWritable: false })),
  ];
  return send([new TransactionInstruction({ programId: TURNOUT, keys, data: Buffer.from([2]) })],
    `Resolve with ${deposits.length} deposit accounts`);
}

async function claim() {
  const ta = await tokenAccount();
  if (!ta) throw new Error(`this wallet has no ${sym()} token account`);
  const keys = [
    { pubkey: me(), isSigner: true, isWritable: true },
    { pubkey: marketKey, isSigner: false, isWritable: false },
    { pubkey: positionPda(marketKey, me()), isSigner: false, isWritable: true },
    { pubkey: market.mint, isSigner: false, isWritable: false },
    { pubkey: ta, isSigner: false, isWritable: true },
    { pubkey: vaultPda(marketKey), isSigner: false, isWritable: true },
    { pubkey: TOKEN, isSigner: false, isWritable: false },
  ];
  return send([new TransactionInstruction({ programId: TURNOUT, keys, data: Buffer.from([4]) })], "Claim");
}

async function voidMarket() {
  const keys = [{ pubkey: marketKey, isSigner: false, isWritable: true }];
  return send([new TransactionInstruction({ programId: TURNOUT, keys, data: Buffer.from([5]) })], "Void");
}

function guard(fn) {
  return async () => {
    busy = true;
    renderPhase();
    try {
      await fn();
    } catch (e) {
      showError(e);
    } finally {
      busy = false;
      renderPhase();
    }
  };
}

$("bet-yes").onclick = guard(() => bet(1));
$("bet-no").onclick = guard(() => bet(0));
$("resolve").onclick = guard(resolve);
$("claim").onclick = guard(claim);
$("void").onclick = guard(voidMarket);
$("settle-claim").onclick = guard(settleAndClaim);
$("rsvp").onclick = guard(rsvp);
$("refund").onclick = guard(refund);

renderWallets();
load().catch((e) => {
  $("question").textContent = `Could not load the market: ${e.message}`;
  console.error(e);
});
setInterval(() => load().catch((e) => console.warn("refresh failed; will retry", e)), 30000);
setInterval(renderPhase, 1000);
