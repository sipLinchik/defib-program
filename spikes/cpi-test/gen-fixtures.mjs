// Generates fixtures for Rust LiteSVM tests of discharge_launch:
//  - fixed test program id / mint keypair (deterministic seeds)
//  - reference account lists for pump create_v2, pump_fees create_fee_sharing_config + update_fee_shares,
//    ATA create, pump buy — built by the official @pump-fun/pump-sdk
//  - live mainnet state of every referenced (existing, non-program) account
// Output: ../../programs/defib/tests/fixtures/launch.json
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
const programKp = Keypair.fromSeed(seed("defib-test-program"));
const mintKp = Keypair.fromSeed(seed("defib-test-mint-0"));
const pid = programKp.publicKey, mint = mintKp.publicKey;
const u64le = (n) => { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(n)); return b; };
const escrow = PublicKey.findProgramAddressSync([Buffer.from("escrow"), u64le(0)], pid)[0];
const heart = PublicKey.findProgramAddressSync([Buffer.from("heart"), mint.toBuffer()], pid)[0];
const burn = PublicKey.findProgramAddressSync([Buffer.from("burn")], pid)[0];
const sharing = P.feeSharingConfigPda(mint);

const G = sdk.decodeGlobal(await conn.getAccountInfo(P.GLOBAL_PDA));
const createV2 = await sdk.createV2Instruction({ mint, name: "GATO Reborn", symbol: "GATOREBORN",
  uri: "https://usedefib.com/meta/0.json", creator: escrow, user: escrow, mayhemMode: false });
const createSharing = await sdk.createFeeSharingConfig({ creator: escrow, mint, pool: null });
const updateShares = await sdk.updateFeeShares({ authority: escrow, mint, bondingCurveComplete: false,
  currentShareholders: [escrow], newShareholders: [{ address: heart, shareBps: 8000 }, { address: burn, shareBps: 2000 }] });
const ata = getAssociatedTokenAddressSync(mint, escrow, true, TOKEN_2022_PROGRAM_ID);
const ataIx = createAssociatedTokenAccountIdempotentInstruction(escrow, ata, escrow, mint, TOKEN_2022_PROGRAM_ID);
const buy = await sdk.getBuyInstructionRaw({ user: escrow, mint, creator: sharing, amount: new BN(1), solAmount: new BN(1),
  tokenProgram: TOKEN_2022_PROGRAM_ID, feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });

const heartAta = getAssociatedTokenAddressSync(mint, heart, true, TOKEN_2022_PROGRAM_ID);
const heartAtaIx = createAssociatedTokenAccountIdempotentInstruction(heart, heartAta, heart, mint, TOKEN_2022_PROGRAM_ID);
const heartBuy = await sdk.getBuyInstructionRaw({ user: heart, mint, creator: sharing, amount: new BN(1), solAmount: new BN(1),
  tokenProgram: TOKEN_2022_PROGRAM_ID, feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });
const heartSell = await sdk.getSellInstructionRaw({ user: heart, mint, creator: sharing, amount: new BN(1), solAmount: new BN(0),
  tokenProgram: TOKEN_2022_PROGRAM_ID, feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });
const traderKp = Keypair.fromSeed(seed("defib-test-trader"));
const trader = traderKp.publicKey;
const traderAta = getAssociatedTokenAddressSync(mint, trader, false, TOKEN_2022_PROGRAM_ID);
const traderAtaIx = createAssociatedTokenAccountIdempotentInstruction(trader, traderAta, trader, mint, TOKEN_2022_PROGRAM_ID);
const traderBuy = await sdk.getBuyInstructionRaw({ user: trader, mint, creator: sharing, amount: new BN(1), solAmount: new BN(1),
  tokenProgram: TOKEN_2022_PROGRAM_ID, feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });
const traderSell = await sdk.getSellInstructionRaw({ user: trader, mint, creator: sharing, amount: new BN(1), solAmount: new BN(0),
  tokenProgram: TOKEN_2022_PROGRAM_ID, feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });
const burnAta = getAssociatedTokenAddressSync(mint, burn, true, TOKEN_2022_PROGRAM_ID);
const burnAtaIx = createAssociatedTokenAccountIdempotentInstruction(burn, burnAta, burn, mint, TOKEN_2022_PROGRAM_ID);
const burnBuy = await sdk.getBuyInstructionRaw({ user: burn, mint, creator: sharing, amount: new BN(1), solAmount: new BN(1),
  tokenProgram: TOKEN_2022_PROGRAM_ID, feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });
const keys = (ix) => ({ program: ix.programId.toBase58(), data: ix.data.toString("hex"),
  keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), signer: k.isSigner, writable: k.isWritable })) });
const ixs = { createV2: keys(createV2), createSharing: keys(createSharing), updateShares: keys(updateShares), ata: keys(ataIx), buy: keys(buy),
  heartAta: keys(heartAtaIx), heartBuy: keys(heartBuy), heartSell: keys(heartSell),
  traderAta: keys(traderAtaIx), traderBuy: keys(traderBuy), traderSell: keys(traderSell),
  burnAta: keys(burnAtaIx), burnBuy: keys(burnBuy) };

const all = [...new Set(Object.values(ixs).flatMap((i) => i.keys.map((k) => k.pubkey)))];
const accounts = {};
for (let i = 0; i < all.length; i += 100) {
  const batch = all.slice(i, i + 100);
  const infos = await conn.getMultipleAccountsInfo(batch.map((k) => new PublicKey(k)));
  infos.forEach((info, j) => { if (info && !info.executable) accounts[batch[j]] = { lamports: info.lamports, owner: info.owner.toBase58(), data: info.data.toString("base64") }; });
}
const out = { programId: pid.toBase58(), programSecret: Buffer.from(programKp.secretKey).toString("hex"),
  mint: mint.toBase58(), mintSecret: Buffer.from(mintKp.secretKey).toString("hex"), escrow: escrow.toBase58(), heart: heart.toBase58(),
  burn: burn.toBase58(), sharing: sharing.toBase58(), escrowAta: ata.toBase58(), heartAta: heartAta.toBase58(), traderSecret: Buffer.from(traderKp.secretKey).toString("hex"), traderAta: traderAta.toBase58(), burnAta: burnAta.toBase58(), fetchedAt: new Date().toISOString(), ixs, accounts };
fs.mkdirSync("../../programs/defib/tests/fixtures", { recursive: true });
fs.writeFileSync("../../programs/defib/tests/fixtures/launch.json", JSON.stringify(out, null, 1));
console.log("keys", all.length, "existing accounts", Object.keys(accounts).length,
  Object.fromEntries(Object.entries(ixs).map(([k, v]) => [k, v.keys.length])));
