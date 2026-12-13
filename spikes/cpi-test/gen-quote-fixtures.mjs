// Fixtures for heart_tick modes 5/6: a coin "QC" whose curve is quoted in the test buyback token
// (defib-test-mint-0, the coin launched in launch.json) — account lists built by the official @pump-fun/pump-sdk.
// Output: ../../programs/defib/tests/fixtures/quote.json
import { Connection, Keypair, PublicKey } from "@solana/web3.js";
import { PumpSdk } from "@pump-fun/pump-sdk";
import * as P from "@pump-fun/pump-sdk";
import { createAssociatedTokenAccountIdempotentInstruction, getAssociatedTokenAddressSync, TOKEN_2022_PROGRAM_ID } from "@solana/spl-token";
import BN from "bn.js";
import crypto from "node:crypto";
import fs from "node:fs";

const RPC = process.env.RPC ?? "https://api.mainnet-beta.solana.com";
const conn = new Connection(RPC, "confirmed");
const sdk = new PumpSdk();
const seed = (s) => crypto.createHash("sha256").update(s).digest();
const pid = Keypair.fromSeed(seed("defib-test-program")).publicKey;
const quote = Keypair.fromSeed(seed("defib-test-mint-0")).publicKey; // plays the buyback token
const qcKp = Keypair.fromSeed(seed("defib-test-quote-coin-0"));
const creatorKp = Keypair.fromSeed(seed("defib-test-qc-creator"));
const mint = qcKp.publicKey, creator = creatorKp.publicKey;
const heart = PublicKey.findProgramAddressSync([Buffer.from("heart"), mint.toBuffer()], pid)[0];
const burn = PublicKey.findProgramAddressSync([Buffer.from("burn")], pid)[0];
const sharing = P.feeSharingConfigPda(mint);
const T22 = TOKEN_2022_PROGRAM_ID;
const G = sdk.decodeGlobal(await conn.getAccountInfo(P.GLOBAL_PDA));
const fr = { feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] };

const create = await sdk.createV2Instruction({ mint, name: "QC Test", symbol: "QCT", uri: "https://usedefib.com/meta/qc.json",
  creator, user: creator, mayhemMode: false, quoteMint: quote, quoteTokenProgram: T22, creatorFeeBps: new BN(100), pumpQuote: { chain: [] } });
const createSharing = await sdk.createFeeSharingConfig({ creator, mint, pool: null });
const updateShares = await sdk.updateFeeSharesV2({ authority: creator, mint, currentShareholders: [creator], quoteMint: quote, quoteTokenProgram: T22,
  bondingCurveComplete: false, newShareholders: [{ address: heart, shareBps: 8000 }, { address: burn, shareBps: 2000 }] });
const heartAta = getAssociatedTokenAddressSync(mint, heart, true, T22);
const heartQuoteAta = getAssociatedTokenAddressSync(quote, heart, true, T22);
const heartAtaIx = createAssociatedTokenAccountIdempotentInstruction(heart, heartAta, heart, mint, T22);
const heartQuoteAtaIx = createAssociatedTokenAccountIdempotentInstruction(creator, heartQuoteAta, heart, quote, T22);
const v2 = { mint, creator: sharing, amount: new BN(1), quoteAmount: new BN(1), tokenProgram: T22, quoteMint: quote, quoteTokenProgram: T22, ...fr };
const heartBuy = await sdk.getBuyV2InstructionRaw({ user: heart, ...v2 });
const heartSell = await sdk.getSellV2InstructionRaw({ user: heart, ...v2, quoteAmount: new BN(0) });
const traderKp = Keypair.fromSeed(seed("defib-test-trader"));
const trader = traderKp.publicKey;
const traderAtaIx = createAssociatedTokenAccountIdempotentInstruction(trader, getAssociatedTokenAddressSync(mint, trader, false, T22), trader, mint, T22);
const traderBuy = await sdk.getBuyV2InstructionRaw({ user: trader, ...v2 });
const traderSell = await sdk.getSellV2InstructionRaw({ user: trader, ...v2, quoteAmount: new BN(0) });
const keys = (ix) => ({ program: ix.programId.toBase58(), data: ix.data.toString("hex"),
  keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), signer: k.isSigner, writable: k.isWritable })) });
const ixs = { create: keys(create), createSharing: keys(createSharing), updateShares: keys(updateShares), heartAta: keys(heartAtaIx),
  heartQuoteAta: keys(heartQuoteAtaIx), heartBuy: keys(heartBuy), heartSell: keys(heartSell), traderAta: keys(traderAtaIx),
  traderBuy: keys(traderBuy), traderSell: keys(traderSell) };
const all = [...new Set(Object.values(ixs).flatMap((i) => i.keys.map((k) => k.pubkey)))];
const accounts = {};
for (let i = 0; i < all.length; i += 100) {
  const batch = all.slice(i, i + 100);
  const infos = await conn.getMultipleAccountsInfo(batch.map((k) => new PublicKey(k)));
  infos.forEach((info, j) => { if (info && !info.executable) accounts[batch[j]] = { lamports: info.lamports, owner: info.owner.toBase58(), data: info.data.toString("base64") }; });
}
const out = { mint: mint.toBase58(), mintSecret: Buffer.from(qcKp.secretKey).toString("hex"), creatorSecret: Buffer.from(creatorKp.secretKey).toString("hex"),
  quote: quote.toBase58(), heart: heart.toBase58(), sharing: sharing.toBase58(), heartAta: heartAta.toBase58(), heartQuoteAta: heartQuoteAta.toBase58(),
  curve: P.bondingCurvePda(mint).toBase58(), fetchedAt: new Date().toISOString(), ixs, accounts };
fs.writeFileSync("../../programs/defib/tests/fixtures/quote.json", JSON.stringify(out, null, 1));
console.log("keys", all.length, "existing", Object.keys(accounts).length, Object.fromEntries(Object.entries(ixs).map(([k, v]) => [k, v.keys.length])));
