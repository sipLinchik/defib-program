// Fixtures for heart_tick / burn_defib on PumpSwap: a real migrated pump coin's canonical pool,
// SDK-built buy/sell instructions with user = our heart PDA (fixed test program id), live accounts.
// Output: ../../programs/defib/tests/fixtures/amm.json
import { Connection, Keypair, PublicKey } from "@solana/web3.js";
import { PumpAmmSdk, OnlinePumpAmmSdk } from "@pump-fun/pump-sdk/swap";
import * as P from "@pump-fun/pump-sdk";
import BN from "bn.js";
import crypto from "node:crypto";
import fs from "node:fs";

const conn = new Connection(process.env.RPC ?? "https://api.mainnet-beta.solana.com", "confirmed");
const seed = (s) => crypto.createHash("sha256").update(s).digest();
const pid = Keypair.fromSeed(seed("defib-test-program")).publicKey;
const mint = new PublicKey(process.argv[2]);
const heart = PublicKey.findProgramAddressSync([Buffer.from("heart"), mint.toBuffer()], pid)[0];
const pool = P.canonicalPumpPoolPda(mint);
const online = new OnlinePumpAmmSdk(conn), off = new PumpAmmSdk();
const state = await online.swapSolanaState(pool, heart);
const buyIxs = await off.buyQuoteInput(state, new BN(10_000_000), 2);
const sellIxs = await off.sellBaseInput(state, new BN(1_000_000), 2);
const burn = PublicKey.findProgramAddressSync([Buffer.from("burn")], pid)[0];
const burnState = await online.swapSolanaState(pool, burn);
const burnBuyIxs = await off.buyQuoteInput(burnState, new BN(10_000_000), 2);
const describe = (ixs) => ixs.map((ix) => ({ program: ix.programId.toBase58(), data: ix.data.toString("hex"),
  keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), signer: k.isSigner, writable: k.isWritable })) }));
const all = [...new Set([...buyIxs, ...sellIxs, ...burnBuyIxs].flatMap((ix) => ix.keys.map((k) => k.pubkey.toBase58())))];
const accounts = {};
for (let i = 0; i < all.length; i += 100) {
  const batch = all.slice(i, i + 100);
  const infos = await conn.getMultipleAccountsInfo(batch.map((k) => new PublicKey(k)));
  infos.forEach((info, j) => { if (info && !info.executable) accounts[batch[j]] = { lamports: info.lamports, owner: info.owner.toBase58(), data: info.data.toString("base64") }; });
}
// the mint itself + its curve (complete) too
for (const k of [mint, P.bondingCurvePda(mint)]) {
  const info = await conn.getAccountInfo(k);
  if (info) accounts[k.toBase58()] = { lamports: info.lamports, owner: info.owner.toBase58(), data: info.data.toString("base64") };
}
fs.writeFileSync("../../programs/defib/tests/fixtures/amm.json", JSON.stringify({ programId: pid.toBase58(), mint: mint.toBase58(), pool: pool.toBase58(),
  heart: heart.toBase58(), curve: P.bondingCurvePda(mint).toBase58(), buy: describe(buyIxs), sell: describe(sellIxs), burnBuy: describe(burnBuyIxs), burn: burn.toBase58(), accounts, fetchedAt: new Date().toISOString() }, null, 1));
console.log("pool", pool.toBase58(), "owner", accounts[pool.toBase58()]?.owner);
console.log("buy ixs:", buyIxs.map((ix) => `${ix.programId.toBase58().slice(0, 6)}(${ix.keys.length})`).join(" "));
console.log("sell ixs:", sellIxs.map((ix) => `${ix.programId.toBase58().slice(0, 6)}(${ix.keys.length})`).join(" "));
