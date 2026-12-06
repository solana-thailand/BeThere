// BeThere Turnout Markets: local demo page (devnet). No build step.
// Reads the market and the escrow's deposit accounts straight from the RPC,
// and sends bet / resolve / claim through a Wallet Standard wallet.
import {
  Connection, PublicKey, Transaction, TransactionInstruction, SystemProgram, SYSVAR_RENT_PUBKEY,
} from "https://esm.sh/@solana/web3.js@1.99.0";
import { getWallets } from "https://esm.sh/@wallet-standard/app@1.1.1";
import bs58 from "https://esm.sh/bs58@6.0.0";
import { Buffer } from "https://esm.sh/buffer@6.0.3";

const TURNOUT = new PublicKey("6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX");
const ESCROW_PROGRAM = new PublicKey("C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T");
const TOKEN = new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const UNIT = 1_000_000; // TEST has 6 decimals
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

function decodeDeposit(pubkey, d) {
  // bethere-escrow AttendeeDeposit: disc 2, version, attendee @2, event @34,
  // amount @66, deposited_at @74, checked_in @82, refunded @83, bump @84.
  return { pubkey, attendee: d.slice(2, 34), checkedIn: d[82] === 1, refunded: d[83] === 1 };
}

function decodePosition(d) {
  const v = new DataView(d.buffer, d.byteOffset, d.byteLength);
  return { yes: Number(v.getBigUint64(66, true)), no: Number(v.getBigUint64(74, true)), claimed: d[82] === 1 };
}

const fmt = (n) => (n / UNIT).toLocaleString(undefined, { maximumFractionDigits: 6 });
const pct = (a, b) => (b ? Math.round((100 * a) / b) : 0);

function byteCompare(a, b) {
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return a[i] - b[i];
  return 0;
}

// ---------------------------------------------------------------- state

let marketKey = null;
let market = null;
let deposits = [];
let chainNow = null;
let wallet = null;
let account = null;

const pda = (seeds) => PublicKey.findProgramAddressSync(seeds, TURNOUT)[0];
const vaultPda = (m) => pda([Buffer.from("vault"), m.toBuffer()]);
const positionPda = (m, who) => pda([Buffer.from("position"), m.toBuffer(), who.toBuffer()]);

async function load() {
  const raw = params.get("market");
  if (!raw) {
    $("question").textContent = "Add ?market=<market address> to the URL";
    return;
  }
  marketKey = new PublicKey(raw);
  const [info, slot] = await Promise.all([connection.getAccountInfo(marketKey), connection.getSlot()]);
  if (!info) throw new Error("market account not found on this cluster");
  market = decodeMarket(info.data);
  const list = await connection.getProgramAccounts(ESCROW_PROGRAM, {
    filters: [{ dataSize: DEPOSIT_LEN }, { memcmp: { offset: 34, bytes: market.escrow.toBase58() } }],
  });
  deposits = list.map((a) => decodeDeposit(a.pubkey, a.account.data))
    .sort((a, b) => byteCompare(a.attendee, b.attendee));
  chainNow = await connection.getBlockTime(slot);
  render();
  if (account) await renderPosition();
}

function when(ts) {
  const d = new Date(ts * 1000);
  const left = ts - (chainNow ?? Math.floor(Date.now() / 1000));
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
  $("question").textContent = `Will at least ${m.threshold / 100}% of depositors check in?`;
  const pill = $("status-pill");
  pill.textContent = status;
  pill.className = "pill " + (m.status === 0 ? "open" : m.status === 1 ? "yes" : m.status === 2 ? "no" : "");
  $("t-close").textContent = when(m.closeTs);
  $("t-end").textContent = when(m.eventEnd);
  $("t-deadline").textContent = when(m.deadline);

  const total = m.yes + m.no;
  const implied = total ? pct(m.yes, total) : null;
  $("forecast-pct").textContent = implied === null ? "no bets" : `${implied}% Yes`;
  $("forecast-bar").style.width = `${implied ?? 0}%`;
  $("pools").textContent = `Pools: Yes ${fmt(m.yes)} TEST · No ${fmt(m.no)} TEST`;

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
  await renderPosition();
}

function me() {
  return new PublicKey(account.address);
}

async function tokenAccount() {
  const r = await connection.getTokenAccountsByOwner(me(), { mint: market.mint });
  return r.value.length ? r.value[0].pubkey : null;
}

async function renderPosition() {
  const ta = await tokenAccount();
  let bal = "no TEST token account";
  if (ta) bal = `${fmt(Number((await connection.getTokenAccountBalance(ta)).value.amount))} TEST`;
  const pos = await connection.getAccountInfo(positionPda(marketKey, me()));
  let line = `Balance: ${bal}.`;
  if (pos) {
    const p = decodePosition(pos.data);
    line += ` Your stakes: Yes ${fmt(p.yes)}, No ${fmt(p.no)}${p.claimed ? " (claimed)" : ""}.`;
  } else {
    line += " No bets from this wallet yet.";
  }
  if (!ta) line += " TEST tokens come from the demo setup: the demo payer can mint TEST to this wallet.";
  $("position").textContent = line;
}

// ---------------------------------------------------------------- transactions

function log(html) {
  $("tx-log").innerHTML = html;
}

function showError(e) {
  console.warn(e);
  const text = String(e?.message || e);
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
  log(`${label}: sent, confirming… <a href="${explorer("tx", sig)}" target="_blank" rel="noopener">${sig}</a>`);
  const res = await connection.confirmTransaction({ signature: sig, blockhash, lastValidBlockHeight }, "confirmed");
  if (res.value.err) {
    const err = JSON.stringify(res.value.err);
    const code = res.value.err?.InstructionError?.[1]?.Custom;
    throw new Error(`${label} failed on chain: ${code !== undefined ? `custom program error: 0x${code.toString(16)}` : err} (${sig})`);
  }
  log(`${label}: confirmed <a href="${explorer("tx", sig)}" target="_blank" rel="noopener">${sig}</a>`);
  window.lastSignature = sig;
  await load();
  return sig;
}

async function bet(side) {
  const amount = Math.round(Number($("amount").value) * UNIT);
  if (!(amount > 0)) throw new Error("enter a stake above 0");
  const ta = await tokenAccount();
  if (!ta) throw new Error("this wallet has no TEST token account (see the note above)");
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
    `Bet ${side ? "Yes" : "No"} ${fmt(amount)} TEST`);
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
  if (!ta) throw new Error("this wallet has no TEST token account");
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

function guard(fn) {
  return async () => {
    const buttons = document.querySelectorAll("#wallet-actions button");
    buttons.forEach((b) => (b.disabled = true));
    try {
      await fn();
    } catch (e) {
      showError(e);
    } finally {
      buttons.forEach((b) => (b.disabled = false));
    }
  };
}

$("bet-yes").onclick = guard(() => bet(1));
$("bet-no").onclick = guard(() => bet(0));
$("resolve").onclick = guard(resolve);
$("claim").onclick = guard(claim);

renderWallets();
load().catch((e) => {
  $("question").textContent = `Could not load the market: ${e.message}`;
  console.error(e);
});
setInterval(() => load().catch(() => {}), 15000);
