// Fixtures for discharge_quote_buy + discharge_launch_quoted: Rebirth #1 launched quoted in the test buyback token
// (defib-test-mint-0, launched as Rebirth #0 in launch.json). Account lists from the official @pump-fun/pump-sdk.
// Output: ../../programs/defib/tests/fixtures/pair.json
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
const T22 = TOKEN_2022_PROGRAM_ID;
const seed = (s) => crypto.createHash("sha256").update(s).digest();
const pid = Keypair.fromSeed(seed("defib-test-program")).publicKey;
const quote = Keypair.fromSeed(seed("defib-test-mint-0")).publicKey;
const mintKp = Keypair.fromSeed(seed("defib-test-pair-mint-0"));
const mint = mintKp.publicKey;
const u64le = (n) => { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(n)); return b; };
const escrow = PublicKey.findProgramAddressSync([Buffer.from("escrow"), u64le(1)], pid)[0];
const heart = PublicKey.findProgramAddressSync([Buffer.from("heart"), mint.toBuffer()], pid)[0];
const burn = PublicKey.findProgramAddressSync([Buffer.from("burn")], pid)[0];
const G = sdk.decodeGlobal(await conn.getAccountInfo(P.GLOBAL_PDA));
const fr = { feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] };

// step 1: escrow buys the buyback token on its (SOL) curve
const eqAta = getAssociatedTokenAddressSync(quote, escrow, true, T22);
const escrowQuoteAta = createAssociatedTokenAccountIdempotentInstruction(escrow, eqAta, escrow, quote, T22);
const escrowQuoteBuy = await sdk.getBuyInstructionRaw({ user: escrow, mint: quote, creator: P.feeSharingConfigPda(quote), amount: new BN(1),
  solAmount: new BN(1), tokenProgram: T22, ...fr });
// step 2: launch quoted in it
const create = await sdk.createV2Instruction({ mint, name: "GATO Reborn", symbol: "GATOREBORN", uri: "https://usedefib.com/meta/0.json",
  creator: escrow, user: escrow, mayhemMode: false, quoteMint: quote, quoteTokenProgram: T22, creatorFeeBps: new BN(100), pumpQuote: { chain: [] } });
const createSharing = await sdk.createFeeSharingConfig({ creator: escrow, mint, pool: null });
const updateShares = await sdk.updateFeeSharesV2({ authority: escrow, mint, currentShareholders: [escrow], quoteMint: quote, quoteTokenProgram: T22,
  bondingCurveComplete: false, newShareholders: [{ address: heart, shareBps: 8000 }, { address: burn, shareBps: 2000 }] });
const buy = await sdk.getBuyV2InstructionRaw({ user: escrow, mint, creator: P.feeSharingConfigPda(mint), amount: new BN(1), quoteAmount: new BN(1),
  tokenProgram: T22, quoteMint: quote, quoteTokenProgram: T22, ...fr });
const keys = (ix) => ({ program: ix.programId.toBase58(), data: ix.data.toString("hex"),
  keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), signer: k.isSigner, writable: k.isWritable })) });
const ixs = { escrowQuoteAta: keys(escrowQuoteAta), escrowQuoteBuy: keys(escrowQuoteBuy), create: keys(create), createSharing: keys(createSharing),
  updateShares: keys(updateShares), buy: keys(buy) };
const all = [...new Set(Object.values(ixs).flatMap((i) => i.keys.map((k) => k.pubkey)))];
const accounts = {};
for (let i = 0; i < all.length; i += 100) {
  const batch = all.slice(i, i + 100);
  const infos = await conn.getMultipleAccountsInfo(batch.map((k) => new PublicKey(k)));
  infos.forEach((info, j) => { if (info && !info.executable) accounts[batch[j]] = { lamports: info.lamports, owner: info.owner.toBase58(), data: info.data.toString("base64") }; });
}
const out = { mint: mint.toBase58(), mintSecret: Buffer.from(mintKp.secretKey).toString("hex"), quote: quote.toBase58(), escrow: escrow.toBase58(),
  escrowQuoteAta: eqAta.toBase58(), heart: heart.toBase58(), sharing: P.feeSharingConfigPda(mint).toBase58(),
  creatorVault: updateShares.keys[7].pubkey.toBase58(), fetchedAt: new Date().toISOString(), ixs, accounts };
fs.writeFileSync("../../programs/defib/tests/fixtures/pair.json", JSON.stringify(out, null, 1));
console.log("keys", all.length, "existing", Object.keys(accounts).length, Object.fromEntries(Object.entries(ixs).map(([k, v]) => [k, v.keys.length])));
