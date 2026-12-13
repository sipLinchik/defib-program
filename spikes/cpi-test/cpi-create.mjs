// Spike: can a program create a pump.fun coin via CPI (create_v2) with its own
// PDA as payer AND creator, then buy with that PDA? Runs on LiteSVM with the
// real mainnet .so of pump / pump_fees / token-2022 / ATA / mayhem and
// accounts cloned from mainnet.
import { LiteSVM, TransactionMetadata } from "litesvm";
import {
  Connection, Keypair, PublicKey, Transaction, TransactionInstruction,
  ComputeBudgetProgram, LAMPORTS_PER_SOL,
} from "@solana/web3.js";
import { PumpSdk } from "@pump-fun/pump-sdk";
import BN from "bn.js";
import path from "node:path";
import fs from "node:fs";

const FIX = process.env.FIXTURES ?? "/home/dev/defib/program-fixtures";
const PROXY_SO = process.env.PROXY_SO ??
  "/home/dev/defib/defib-program/spikes/cpi-proxy/target/deploy/cpi_proxy.so";
const RPC = process.env.RPC ?? "https://api.mainnet-beta.solana.com";

const PROGRAMS = {
  "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P": "pump.so",
  "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ": "pump_fees.so",
  "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA": "pump_amm.so",
  "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb": "token_2022.so",
  "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA": "spl_token.so",
  "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL": "ata.so",
  "MAyhSmzXzV1pTf7LsNkrNwkWKTo4ougAJ1PPg47MD4e": "mayhem.so",
};

const conn = new Connection(RPC, "confirmed");
const sdk = new PumpSdk();
const svm = new LiteSVM().withSysvars().withBuiltins().withDefaultPrograms();
for (const [id, file] of Object.entries(PROGRAMS)) svm.addProgramFromFile(new PublicKey(id), path.join(FIX, file));
const proxyId = Keypair.generate().publicKey;
svm.addProgramFromFile(proxyId, PROXY_SO);

const cloned = new Set();
async function cloneAccounts(keys) {
  const todo = [...new Set(keys.map((k) => k.toBase58()))].filter(
    (k) => !cloned.has(k) && !PROGRAMS[k] && k !== proxyId.toBase58());
  for (let i = 0; i < todo.length; i += 100) {
    const batch = todo.slice(i, i + 100);
    const infos = await conn.getMultipleAccountsInfo(batch.map((k) => new PublicKey(k)));
    infos.forEach((info, j) => {
      cloned.add(batch[j]);
      if (!info || info.executable) return;
      svm.setAccount(new PublicKey(batch[j]), {
        lamports: info.lamports, data: info.data, owner: info.owner, executable: false, rentEpoch: 0,
      });
    });
  }
}

function send(ixs, signers, label) {
  const tx = new Transaction().add(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }), ...ixs);
  tx.recentBlockhash = svm.latestBlockhash();
  tx.feePayer = signers[0].publicKey;
  tx.sign(...signers);
  const res = svm.sendTransaction(tx);
  const ok = res instanceof TransactionMetadata;
  const logs = ok ? res.logs() : res.meta().logs();
  console.log(`\n=== ${label}: ${ok ? "OK" : "FAILED " + res.err()} (CU ${ok ? res.computeUnitsConsumed() : res.meta().computeUnitsConsumed()})`);
  if (!ok || process.env.VERBOSE) console.log(logs.join("\n"));
  svm.expireBlockhash();
  return ok;
}

// Wrap an instruction so that it is invoked by the proxy program with PDA signing.
function viaProxy(ix, bump) {
  return new TransactionInstruction({
    programId: proxyId,
    keys: [
      { pubkey: ix.programId, isSigner: false, isWritable: false },
      ...ix.keys.map((k) => ({ ...k, isSigner: k.isSigner && !k.pubkey.equals(escrow) })),
    ],
    data: Buffer.concat([Buffer.from([bump]), ix.data]),
  });
}

const payer = Keypair.generate();
svm.airdrop(payer.publicKey, BigInt(10 * LAMPORTS_PER_SOL));
const [escrow, bump] = PublicKey.findProgramAddressSync([Buffer.from("escrow")], proxyId);
svm.airdrop(escrow, BigInt(2 * LAMPORTS_PER_SOL));
console.log("proxy", proxyId.toBase58(), "escrow PDA", escrow.toBase58());


async function createIx({ mint, user, creator, feeBps }) {
  return sdk.createV2Instruction({
    mint, name: "Spike Reborn", symbol: "SPIKERB", uri: "https://usedefib.com/meta/spike.json",
    creator, user, mayhemMode: false, creatorFeeBps: feeBps ? new BN(feeBps) : undefined,
  });
}

// --- 1. control: direct create_v2 with a normal wallet
{
  const mint = Keypair.generate();
  const ix = await createIx({ mint: mint.publicKey, user: payer.publicKey, creator: payer.publicKey });
  await cloneAccounts(ix.keys.map((k) => k.pubkey));
  send([ix], [payer, mint], "control: direct create_v2 (wallet payer+creator)");
}

// --- 2. CPI: proxy invokes create_v2, payer = escrow PDA, creator = escrow PDA, creator fee 1%
let cpiMint;
{
  const mint = Keypair.generate();
  const ix = await createIx({ mint: mint.publicKey, user: escrow, creator: escrow, feeBps: 100 });
  await cloneAccounts(ix.keys.map((k) => k.pubkey));
  if (send([viaProxy(ix, bump)], [payer, mint], "CPI create_v2 (PDA payer+creator, fee 1%)")) cpiMint = mint.publicKey;
}

// --- 2b. CPI create_v2 without creator fee override (default)
{
  const mint = Keypair.generate();
  const ix = await createIx({ mint: mint.publicKey, user: escrow, creator: escrow });
  await cloneAccounts(ix.keys.map((k) => k.pubkey));
  send([viaProxy(ix, bump)], [payer, mint], "CPI create_v2 (PDA payer+creator, default fee)");
}

fs.writeFileSync("/tmp/defib-cpi-spike.json", JSON.stringify({ proxy: proxyId.toBase58(), escrow: escrow.toBase58(), cpiMint: cpiMint?.toBase58() }));
export { svm, sdk, send, viaProxy, cloneAccounts, escrow, bump, payer, cpiMint, conn };

// ---------------- part 2: buy + fee-sharing lock, all from the PDA via CPI ----------------
import { createAssociatedTokenAccountIdempotentInstruction, getAssociatedTokenAddressSync, TOKEN_2022_PROGRAM_ID } from "@solana/spl-token";
import * as P from "@pump-fun/pump-sdk";
if (cpiMint) {
  const mint = cpiMint;
  const bcAddr = P.bondingCurvePda(mint);
  const bc = sdk.decodeBondingCurve({ ...svm.getAccount(bcAddr), data: Buffer.from(svm.getAccount(bcAddr).data) });
  console.log("\nbonding curve creator =", bc.creator.toBase58(), bc.creator.equals(escrow) ? "(= escrow PDA ✓)" : "(✗)");
  for (const k of Object.keys(bc)) if (/fee|Fee/.test(k)) console.log("  curve", k, String(bc[k]));
  { const d = Buffer.from(svm.getAccount(bcAddr).data); console.log("  curve raw len", d.length, "bytes[115..131]", d.subarray(115,131).toString("hex")); }

  const gAddr = PublicKey.findProgramAddressSync([Buffer.from("global")], new PublicKey("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P"))[0];
  const G = sdk.decodeGlobal({ ...svm.getAccount(gAddr), data: Buffer.from(svm.getAccount(gAddr).data) });
  // 2a. buy worth via CPI, user = PDA
  const ata = getAssociatedTokenAddressSync(mint, escrow, true, TOKEN_2022_PROGRAM_ID);
  const ataIx = createAssociatedTokenAccountIdempotentInstruction(escrow, ata, escrow, mint, TOKEN_2022_PROGRAM_ID);
  const buyIx = await sdk.getBuyInstructionRaw({ user: escrow, mint, creator: bc.creator,
    amount: new BN("1000000000000"), solAmount: new BN(100_000_000), tokenProgram: TOKEN_2022_PROGRAM_ID,
    feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });
  await cloneAccounts([...buyIx.keys, ...ataIx.keys].map((k) => k.pubkey));
  const before = svm.getBalance(escrow);
  send([viaProxy(ataIx, bump), viaProxy(buyIx, bump)], [payer], "CPI buy 1M tokens (user = PDA)");
  console.log("  escrow spent lamports:", Number(before - svm.getBalance(escrow)), "token acct exists:", !!svm.getAccount(ata));

  // 2b. create sharing config, payer = PDA (= creator)
  const csIx = await sdk.createFeeSharingConfig({ creator: escrow, mint, pool: null });
  await cloneAccounts(csIx.keys.map((k) => k.pubkey));
  send([viaProxy(csIx, bump)], [payer], "CPI create_fee_sharing_config (payer = creator PDA)");

  // 2c. lock 80/20 to two PDAs of "our program"
  const heart = PublicKey.findProgramAddressSync([Buffer.from("heart"), mint.toBuffer()], proxyId)[0];
  const burn = PublicKey.findProgramAddressSync([Buffer.from("burn")], proxyId)[0];
  const scAddr = P.feeSharingConfigPda(mint);
  const sc0 = sdk.decodeSharingConfig({ ...svm.getAccount(scAddr), data: Buffer.from(svm.getAccount(scAddr).data) });
  console.log("  sharing_config admin =", sc0.admin.toBase58(), "shareholders =", sc0.shareholders.map((s) => s.address.toBase58() + ":" + s.shareBps));
  const upIx = await sdk.updateFeeShares({ authority: escrow, mint, bondingCurveComplete: false,
    currentShareholders: sc0.shareholders.map((s) => s.address),
    newShareholders: [{ address: heart, shareBps: 8000 }, { address: burn, shareBps: 2000 }] });
  await cloneAccounts(upIx.keys.map((k) => k.pubkey));
  send([viaProxy(upIx, bump)], [payer], "CPI update_fee_shares [heart 80 / burn 20]");
  const sc1 = sdk.decodeSharingConfig({ ...svm.getAccount(scAddr), data: Buffer.from(svm.getAccount(scAddr).data) });
  console.log("  after: admin_revoked =", sc1.adminRevoked, "status =", JSON.stringify(sc1.status), "shareholders =", sc1.shareholders.map((s) => s.address.toBase58().slice(0, 6) + ":" + s.shareBps));

  // 2d. try to change the split again (must fail = locked)
  const up2 = await sdk.updateFeeShares({ authority: escrow, mint, bondingCurveComplete: false,
    currentShareholders: [heart, burn], newShareholders: [{ address: payer.publicKey, shareBps: 10000 }] });
  const relocked = !send([viaProxy(up2, bump)], [payer], "EXPECT FAIL: second update_fee_shares → attacker wallet");
  console.log("  lock holds:", relocked);
}

// ---------------- part 3: trades after lock → permissionless distribute 80/20 ----------------
if (cpiMint) {
  const mint = cpiMint;
  const heart = PublicKey.findProgramAddressSync([Buffer.from("heart"), mint.toBuffer()], proxyId)[0];
  const burn = PublicKey.findProgramAddressSync([Buffer.from("burn")], proxyId)[0];
  const gAddr = PublicKey.findProgramAddressSync([Buffer.from("global")], new PublicKey("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P"))[0];
  const G = sdk.decodeGlobal({ ...svm.getAccount(gAddr), data: Buffer.from(svm.getAccount(gAddr).data) });
  const trader = Keypair.generate(); svm.airdrop(trader.publicKey, BigInt(5 * LAMPORTS_PER_SOL));
  const tAta = getAssociatedTokenAddressSync(mint, trader.publicKey, false, TOKEN_2022_PROGRAM_ID);
  const bc = sdk.decodeBondingCurve({ ...svm.getAccount(P.bondingCurvePda(mint)), data: Buffer.from(svm.getAccount(P.bondingCurvePda(mint)).data) });
  const buy = await sdk.getBuyInstructionRaw({ user: trader.publicKey, mint, creator: bc.creator,
    amount: new BN("20000000000000"), solAmount: new BN(2 * LAMPORTS_PER_SOL), tokenProgram: TOKEN_2022_PROGRAM_ID,
    feeRecipient: G.feeRecipients[0], buybackFeeRecipient: G.buybackFeeRecipients[0] });
  await cloneAccounts(buy.keys.map((k) => k.pubkey));
  const cv = P.creatorVaultPda(P.feeSharingConfigPda(mint));
  const cvBefore = svm.getBalance(cv) ?? 0n;
  send([createAssociatedTokenAccountIdempotentInstruction(trader.publicKey, tAta, trader.publicKey, mint, TOKEN_2022_PROGRAM_ID), buy],
    [trader], "trader buys 20M tokens after lock");
  const cvAfter = svm.getBalance(cv) ?? 0n;
  console.log("  creator vault (sharing config) accrued:", Number(cvAfter - cvBefore), "lamports");

  // recipients must exist (rent-exempt) — fund heart/burn PDAs as our program would on init
  for (const a of [heart, burn]) svm.airdrop(a, 890_880n);
  const scAddr = P.feeSharingConfigPda(mint);
  const sc = sdk.decodeSharingConfig({ ...svm.getAccount(scAddr), data: Buffer.from(svm.getAccount(scAddr).data) });
  const dist = await sdk.distributeCreatorFees({ mint, sharingConfig: sc, sharingConfigAddress: scAddr });
  await cloneAccounts(dist.keys.map((k) => k.pubkey));
  const stranger = Keypair.generate(); svm.airdrop(stranger.publicKey, BigInt(LAMPORTS_PER_SOL));
  const h0 = svm.getBalance(heart), b0 = svm.getBalance(burn);
  send([dist], [stranger], "distribute_creator_fees by a random stranger (no keys)");
  const dh = Number(svm.getBalance(heart) - h0), db = Number(svm.getBalance(burn) - b0);
  console.log("  heart +", dh, " burn +", db, " ratio heart:", (dh / (dh + db)).toFixed(4));
  console.log("  creator fee rate on 2 SOL-ish buy ≈", ((dh + db) / Number(cvAfter - cvBefore) * 100).toFixed(1) + "% of accrued distributed");
}
