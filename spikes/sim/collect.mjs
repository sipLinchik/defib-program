// Collect real pump.fun bonding-curve trades (first WINDOW_H hours of each coin)
// from mainnet via public RPC, decoding pump TradeEvent from tx logs.
// Output: data/<mint>.json = { mint, meta, created, trades:[{t,buy,sol,tok,vsol,vtok,cfee,cbps,user}] }
import { PublicKey } from "@solana/web3.js";
import * as P from "@pump-fun/pump-sdk";
import fs from "node:fs";

const SIG_RPC = process.env.HELIUS_RPC_URL ?? "https://api.mainnet-beta.solana.com";
const TX_RPC = process.env.HELIUS_RPC_URL ?? "https://solana-rpc.publicnode.com";
const WINDOW_H = Number(process.env.WINDOW_H ?? 3);
const CAP = Number(process.env.CAP ?? 600);
const RPS = Number(process.env.RPS ?? 4);
const idl = JSON.parse(fs.readFileSync("node_modules/@pump-fun/pump-sdk/src/idl/pump.json"));
const DISC = Buffer.from(idl.events.find((e) => e.name === "TradeEvent").discriminator);
// Fixed TradeEvent prefix (stable across pump versions): mint, sol_amount, token_amount, is_buy, user, timestamp,
// virtual_sol, virtual_tok, real_sol, real_tok, fee_recipient, fee_bps, fee, creator, creator_fee_bps, creator_fee
function decodeTrade(b) {
  if (b.length < 8 + 32 + 8 + 8 + 1 + 32 + 8 + 32 || !b.subarray(0, 8).equals(DISC)) return null;
  let o = 8; const pk = () => { const v = o + 32 <= b.length ? new PublicKey(b.subarray(o, o + 32)).toBase58() : null; o += 32; return v; };
  const u64 = () => { if (o + 8 > b.length) { o += 8; return 0; } const v = Number(b.readBigUInt64LE(o)); o += 8; return v; };
  const d = { mint: pk(), sol: u64(), tok: u64(), buy: b[o++] === 1, user: pk(), t: u64(), vsol: u64(), vtok: u64() };
  u64(); u64(); pk(); d.feeBps = u64(); d.fee = u64(); pk(); d.cbps = u64(); d.cfee = u64();
  return d;
}
function* events(logs) { for (const l of logs) { if (!l.startsWith("Program data: ")) continue; const d = decodeTrade(Buffer.from(l.slice(14), "base64")); if (d) yield d; } }
fs.mkdirSync("data", { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const lastBy = {};
async function rpc(method, params, RPC = SIG_RPC, rps = 20) {
  for (let attempt = 0; attempt < 8; attempt++) {
    const key = RPC; const lastT = lastBy[key] ?? 0; const wait = lastT + 1000 / rps - Date.now(); if (wait > 0) await sleep(wait); lastBy[key] = Date.now();
    try {
      const r = await fetch(RPC, { method: "POST", headers: { "content-type": "application/json" },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }) }).then((r) => r.json());
      if (r.error?.code === 429 || r.error?.code === -32429) { await sleep(1500 * (attempt + 1)); continue; }
      if (r.error) throw new Error(JSON.stringify(r.error));
      return r.result;
    } catch (e) { if (attempt === 7) throw e; await sleep(1000 * (attempt + 1)); }
  }
}
const num = (v) => (v == null ? 0 : Number(v.toString()));

const coins = [];
for (const l of fs.readFileSync("live.jsonl", "utf8").split("\n")) if (l.startsWith("[")) for (const c of JSON.parse(l)) if (!coins.find((x) => x.mint === c.mint)) coins.push(c);

coins.sort((a, b) => b.created_timestamp - a.created_timestamp);
for (const c of coins) {
  const out = `data/${c.mint}.json`;
  if (fs.existsSync(out)) continue;
  const bc = P.bondingCurvePda(new PublicKey(c.mint)).toBase58();
  // page signatures back to creation
  let before, all = [];
  for (;;) {
    const page = await rpc("getSignaturesForAddress", [bc, { limit: 1000, before }]);
    if (!page?.length) break;
    all.push(...page); before = page.at(-1).signature;
    if (page.length < 1000) break;
    if (all.length >= 40000) { all = null; break; }
  }
  if (!all) { console.log(new Date().toISOString(), c.symbol, "SKIP: >40k curve signatures, creation not reached"); fs.writeFileSync(out, JSON.stringify({ mint: c.mint, skipped: true, trades: [] })); continue; }
  console.log(new Date().toISOString(), c.symbol, "sigs", all.length, "fetching window…");
  all = all.filter((s) => !s.err).reverse(); // oldest first
  const created = all[0]?.blockTime ?? Math.floor(c.created_timestamp / 1000);
  const winAll = all.filter((s) => (s.blockTime ?? 0) <= created + WINDOW_H * 3600);
  const step = Math.max(1, Math.ceil(winAll.length / CAP)); // evenly spaced sample across the whole window
  const inWin = winAll.filter((_, i) => i % step === 0);
  const trades = []; let fallback = 0, missing = 0;
  for (const s of inWin) {
    const params = [s.signature, { encoding: "json", maxSupportedTransactionVersion: 1, commitment: "confirmed" }];
    let tx = await rpc("getTransaction", params, TX_RPC, 25);
    if (!tx) { tx = await rpc("getTransaction", params, SIG_RPC, 1.5); fallback++; }
    if (!tx) missing++;
    for (const d of events(tx?.meta?.logMessages ?? [])) if (d.mint === c.mint) trades.push(d);
  }
  const meta = { name: c.name, symbol: c.symbol, complete: c.complete, ath: c.ath_market_cap, mcap: c.usd_market_cap };
  fs.writeFileSync(out, JSON.stringify({ mint: c.mint, meta, created, totalSigs: all.length, windowSigs: inWin.length,
    step, windowAll: winAll.length, missing, coveredUntil: inWin.at(-1)?.blockTime ?? created, trades }));
  console.log(new Date().toISOString(), c.symbol, "sigs", all.length, "window", inWin.length, "trades", trades.length, "fallback", fallback, "missing", missing);
}
console.log("DONE");
