// Fixtures for heart_tick modes 7/8: the coin QC (quote.json, curve quoted in the test buyback token) completes its curve
// and migrate_v2 moves it to its canonical coin/buyback-token PumpSwap pool — inside the test, with the real pump/pump_amm .so.
// No such pool exists on mainnet yet, so the amm account lists are built by the official SDK over the test's own
// post-migration state:
//   1) node gen-qamm-fixtures.mjs                → migrate_v2 ix + the mainnet accounts it touches
//   2) cargo test -p defib --test launch dump_migrated_quoted_pool -- --ignored   (writes /tmp/qamm-state.json)
//   3) node gen-qamm-fixtures.mjs /tmp/qamm-state.json → heart buy/sell ixs on that pool (+ any extra mainnet accounts)
// Output: ../../programs/defib/tests/fixtures/qamm.json
import { Connection, Keypair, PublicKey } from "@solana/web3.js";
import { PumpSdk } from "@pump-fun/pump-sdk";
import * as P from "@pump-fun/pump-sdk";
import { PumpAmmSdk, OnlinePumpAmmSdk } from "@pump-fun/pump-sdk/swap";
import { TOKEN_2022_PROGRAM_ID } from "@solana/spl-token";
import BN from "bn.js";
import crypto from "node:crypto";
import fs from "node:fs";

const OUT = "../../programs/defib/tests/fixtures/qamm.json";
const FX = (n) => JSON.parse(fs.readFileSync(`../../programs/defib/tests/fixtures/${n}`, "utf8"));
const conn = new Connection(process.env.RPC ?? "https://api.mainnet-beta.solana.com", "confirmed");
const seed = (s) => crypto.createHash("sha256").update(s).digest();
const pid = Keypair.fromSeed(seed("defib-test-program")).publicKey;
const quoteFx = FX("quote.json");
const mint = new PublicKey(quoteFx.mint), quote = new PublicKey(quoteFx.quote);
const trader = Keypair.fromSeed(seed("defib-test-trader")).publicKey;
const heart = PublicKey.findProgramAddressSync([Buffer.from("heart"), mint.toBuffer()], pid)[0];
const T22 = TOKEN_2022_PROGRAM_ID;
const describe = (ix) => ({ program: ix.programId.toBase58(), data: ix.data.toString("hex"),
  keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), signer: k.isSigner, writable: k.isWritable })) });
const known = new Set(["launch.json", "quote.json"].flatMap((n) => Object.keys(FX(n).accounts)));
async function fetchMissing(keys, have) {
  const missing = [...new Set(keys)].filter((k) => !known.has(k) && !have.has(k));
  const accounts = {};
  for (let i = 0; i < missing.length; i += 100) {
    const batch = missing.slice(i, i + 100);
    const infos = await conn.getMultipleAccountsInfo(batch.map((k) => new PublicKey(k)));
    infos.forEach((info, j) => { if (info && !info.executable) accounts[batch[j]] = { lamports: info.lamports, owner: info.owner.toBase58(), data: info.data.toString("base64") }; });
  }
  return accounts;
}

const dump = process.argv[2];
if (!dump) {
  const G = new PumpSdk().decodeGlobal(await conn.getAccountInfo(P.GLOBAL_PDA));
  const migrate = await new PumpSdk().migrateV2Instruction({ withdrawAuthority: G.withdrawAuthority, mint, user: trader, quoteMint: quote,
    baseTokenProgram: T22, quoteTokenProgram: T22 });
  const m = describe(migrate);
  const accounts = await fetchMissing(m.keys.map((k) => k.pubkey), new Set());
  const pool = P.canonicalPumpPoolPdaWithQuote(mint, quote).toBase58();
  fs.writeFileSync(OUT, JSON.stringify({ mint: mint.toBase58(), quote: quote.toBase58(), heart: heart.toBase58(), pool, migrate: m, accounts,
    fetchedAt: new Date().toISOString() }, null, 1));
  console.log("migrate_v2 keys", m.keys.length, "pool", pool, "fetched", Object.keys(accounts).length);
} else {
  const out = JSON.parse(fs.readFileSync(OUT, "utf8"));
  const st = JSON.parse(fs.readFileSync(dump, "utf8")).accounts;
  // a Connection over the test's post-migration snapshot (falls back to mainnet for anything the test never touched)
  const info = (k) => st[k] ? { lamports: st[k].lamports, owner: new PublicKey(st[k].owner), data: Buffer.from(st[k].data, "base64"), executable: false } : undefined;
  const fake = { getMultipleAccountsInfo: async (ks) => { const r = ks.map((k) => info(k.toBase58()));
      const miss = ks.filter((_, i) => r[i] === undefined); const got = miss.length ? await conn.getMultipleAccountsInfo(miss) : [];
      return r.map((x) => x === undefined ? got.shift() ?? null : x); },
    getAccountInfo: async (k) => info(k.toBase58()) ?? conn.getAccountInfo(k) };
  const pool = new PublicKey(out.pool);
  const state = await new OnlinePumpAmmSdk(fake).swapSolanaState(pool, heart);
  const amm = new PumpAmmSdk();
  const buy = (await amm.buyQuoteInput(state, new BN(1_000_000), 2)).map(describe);
  const sell = (await amm.sellBaseInput(state, new BN(1_000_000), 2)).map(describe);
  const keys = [...buy, ...sell].flatMap((ix) => ix.keys.map((k) => k.pubkey));
  const extra = await fetchMissing(keys, new Set([...Object.keys(out.accounts), ...Object.keys(st)]));
  Object.assign(out.accounts, extra);
  Object.assign(out, { heartBuy: buy, heartSell: sell, poolFetchedFrom: "test snapshot after migrate_v2", ammFetchedAt: new Date().toISOString() });
  fs.writeFileSync(OUT, JSON.stringify(out, null, 1));
  console.log("buy", buy.map((ix) => `${ix.program.slice(0, 6)}(${ix.keys.length})`).join(" "), "| sell", sell.map((ix) => `${ix.program.slice(0, 6)}(${ix.keys.length})`).join(" "),
    "| extra mainnet accounts", Object.keys(extra).length);
}
