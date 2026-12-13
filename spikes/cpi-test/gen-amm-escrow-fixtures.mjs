// Escrow-side PumpSwap buy segments (Rebirth #0's escrow swapping SOL → the buyback token) on the same live pool
// as amm.json. Instruction lists only — tests reuse amm.json's account snapshot. Output: tests/fixtures/amm-escrow.json
import { Connection, Keypair, PublicKey } from "@solana/web3.js";
import { PumpAmmSdk, OnlinePumpAmmSdk } from "@pump-fun/pump-sdk/swap";
import * as P from "@pump-fun/pump-sdk";
import BN from "bn.js";
import crypto from "node:crypto";
import fs from "node:fs";

const conn = new Connection(process.env.RPC ?? "https://api.mainnet-beta.solana.com", "confirmed");
const seed = (s) => crypto.createHash("sha256").update(s).digest();
const pid = Keypair.fromSeed(seed("defib-test-program")).publicKey;
const amm = JSON.parse(fs.readFileSync("../../programs/defib/tests/fixtures/amm.json", "utf8"));
const mint = new PublicKey(amm.mint);
const u64le = (n) => { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(n)); return b; };
const escrow = PublicKey.findProgramAddressSync([Buffer.from("escrow"), u64le(0)], pid)[0];
const pool = P.canonicalPumpPoolPda(mint);
const state = await new OnlinePumpAmmSdk(conn).swapSolanaState(pool, escrow);
const ixs = await new PumpAmmSdk().buyQuoteInput(state, new BN(10_000_000), 2);
const describe = (ixs) => ixs.map((ix) => ({ program: ix.programId.toBase58(), data: ix.data.toString("hex"),
  keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), signer: k.isSigner, writable: k.isWritable })) }));
const known = new Set(Object.keys(amm.accounts));
const missing = [...new Set(ixs.flatMap((ix) => ix.keys.map((k) => k.pubkey.toBase58())))].filter((k) => !known.has(k));
const infos = await conn.getMultipleAccountsInfo(missing.map((k) => new PublicKey(k)));
const accounts = {};
infos.forEach((info, j) => { if (info && !info.executable) accounts[missing[j]] = { lamports: info.lamports, owner: info.owner.toBase58(), data: info.data.toString("base64") }; });
fs.writeFileSync("../../programs/defib/tests/fixtures/amm-escrow.json", JSON.stringify({ escrow: escrow.toBase58(), escrowBuy: describe(ixs), accounts, fetchedAt: new Date().toISOString() }, null, 1));
console.log("escrow buy ixs:", ixs.map((ix) => `${ix.programId.toBase58().slice(0, 6)}(${ix.keys.length})`).join(" "), "extra accounts", Object.keys(accounts).length);
