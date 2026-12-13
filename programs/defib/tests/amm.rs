//! heart_tick on PumpSwap (modes 3/4) against the REAL mainnet pump_amm .so with a cloned live canonical pool
//! of a migrated pump coin (tests/fixtures/amm.json).
use base64::Engine;
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_clock::Clock;
use solana_instruction::{AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_message::Message;
use solana_signer::Signer;
use solana_transaction::Transaction;
use std::str::FromStr;

const SOL: u64 = 1_000_000_000;
const SO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/deploy/defib.so");
const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../program-fixtures");
const LOADER: Address = Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");
const SYSTEM: Address = Address::from_str_const("11111111111111111111111111111111");
const SPL: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ATA: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

fn a(s: &str) -> Address { Address::from_str(s).unwrap() }
fn pda(seeds: &[&[u8]], pid: &Address) -> Address { Address::find_program_address(seeds, pid).0 }
fn cb(units: u32) -> Instruction { let mut d = vec![2u8]; d.extend(units.to_le_bytes()); Instruction::new_with_bytes(Address::from_str_const("ComputeBudget111111111111111111111111111111"), &d, vec![]) }

fn params() -> Vec<u8> {
    let mut v = vec![];
    v.extend((SOL / 10).to_le_bytes()); v.extend((50 * SOL).to_le_bytes()); v.extend(600u32.to_le_bytes());
    v.extend(15_000u16.to_le_bytes()); v.extend(8_000u16.to_le_bytes()); v.extend(1_200u32.to_le_bytes());
    v.extend((SOL / 20).to_le_bytes()); v.extend(5_000u16.to_le_bytes()); v.extend(500u16.to_le_bytes());
    v.extend(800u16.to_le_bytes()); v.extend(2_000u16.to_le_bytes()); v.extend(1_000u16.to_le_bytes());
    v.extend(2_000u16.to_le_bytes()); v.extend(75u32.to_le_bytes()); v.extend(150u16.to_le_bytes());
    v.extend(2u16.to_le_bytes()); v.extend(1_000u16.to_le_bytes()); v.extend(10_000u32.to_le_bytes());
    v.extend(100u16.to_le_bytes());
    v
}

struct T { svm: LiteSVM, f: serde_json::Value, pid: Address, crank: Keypair, mint: Address, op: Keypair, sel: Keypair }

fn send(svm: &mut LiteSVM, ixs: &[Instruction], signers: &[&Keypair]) -> Result<String, String> {
    let tx = Transaction::new(signers, Message::new(ixs, Some(&signers[0].pubkey())), svm.latest_blockhash());
    let r = svm.send_transaction(tx).map(|m| m.logs.iter().find(|l| l.contains("heart:")).cloned().unwrap_or_default())
        .map_err(|f| format!("{:?}\n{}", f.err, f.meta.logs.join("\n")));
    svm.expire_blockhash();
    r
}

fn setup() -> T {
    let f: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/amm.json")).unwrap()).unwrap();
    let mut svm = LiteSVM::new();
    for (id, file) in [("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P", "pump.so"), ("pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ", "pump_fees.so"),
        ("pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA", "pump_amm.so"), ("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb", "token_2022.so"),
        ("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL", "ata.so"), ("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA", "spl_token.so")] {
        svm.add_program(a(id), &std::fs::read(format!("{FIX}/{file}")).unwrap()).unwrap();
    }
    for (k, v) in f["accounts"].as_object().unwrap() {
        let data = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap();
        svm.set_account(a(k), Account { lamports: v["lamports"].as_u64().unwrap(), data, owner: a(v["owner"].as_str().unwrap()), executable: false, rent_epoch: 0 }).unwrap();
    }
    let pid = a(f["programId"].as_str().unwrap());
    svm.add_program(pid, &std::fs::read(SO).unwrap()).unwrap();
    let auth = Keypair::new();
    let pd = Address::find_program_address(&[pid.as_ref()], &LOADER).0;
    let mut acc = svm.get_account(&pd).unwrap(); acc.data[12] = 1; acc.data[13..45].copy_from_slice(auth.pubkey().as_ref()); svm.set_account(pd, acc).unwrap();
    let (op, sel, crank) = (Keypair::new(), Keypair::new(), Keypair::new());
    for k in [&auth, &crank] { svm.airdrop(&k.pubkey(), 10 * SOL).unwrap(); }
    let mut d = vec![0u8]; d.extend(op.pubkey().as_ref()); d.extend(sel.pubkey().as_ref()); d.extend(params());
    let ix = Instruction::new_with_bytes(pid, &d, vec![AccountMeta::new(auth.pubkey(), true), AccountMeta::new(pda(&[b"config"], &pid), false),
        AccountMeta::new(pda(&[b"charge"], &pid), false), AccountMeta::new(pda(&[b"burn"], &pid), false), AccountMeta::new_readonly(pd, false), AccountMeta::new_readonly(SYSTEM, false)]);
    send(&mut svm, &[ix], &[&auth]).unwrap();
    let mint = a(f["mint"].as_str().unwrap());
    // a heart for this migrated coin (as init_heart would create once its fees are locked to us)
    let (hs, hb) = Address::find_program_address(&[b"heart_state", mint.as_ref()], &pid);
    let mut data = vec![0u8; 160]; data[0] = 0xD3; data[1] = 1; data[2] = hb; data[3..35].copy_from_slice(mint.as_ref());
    svm.set_account(hs, Account { lamports: 10_000_000, data, owner: pid, executable: false, rent_epoch: 0 }).unwrap();
    let heart = pda(&[b"heart", mint.as_ref()], &pid);
    svm.set_account(heart, Account { lamports: SOL, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    svm.airdrop(&op.pubkey(), SOL).unwrap();
    T { svm, f, pid, crank, mint, op, sel }
}

fn keys(v: &serde_json::Value) -> Vec<AccountMeta> {
    v["keys"].as_array().unwrap().iter().map(|k| AccountMeta { pubkey: a(k["pubkey"].as_str().unwrap()), is_signer: false, is_writable: k["writable"].as_bool().unwrap() }).collect()
}
fn hata(t: &T) -> Address { let heart = pda(&[b"heart", t.mint.as_ref()], &t.pid); Address::find_program_address(&[heart.as_ref(), SPL.as_ref(), t.mint.as_ref()], &ATA).0 }

fn tick_ix(t: &T, mode: u8, pool: Address) -> Instruction {
    let heart = pda(&[b"heart", t.mint.as_ref()], &t.pid);
    let mut m = vec![AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(pda(&[b"heart_state", t.mint.as_ref()], &t.pid), false), AccountMeta::new(heart, false), AccountMeta::new(t.mint, false),
        AccountMeta::new(hata(t), false), AccountMeta::new_readonly(pool, false), AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(SPL, false)];
    let (n, list): (u8, Vec<&serde_json::Value>) = if mode == 3 {
        let b = t.f["buy"].as_array().unwrap();
        // [ATA wsol, transfer, sync, ATA base, amm buy, close] → wsol ATA | base ATA | amm
        (b[4]["keys"].as_array().unwrap().len() as u8, vec![&b[0], &b[3], &b[4]])
    } else {
        let s = t.f["sell"].as_array().unwrap();
        (s[1]["keys"].as_array().unwrap().len() as u8, vec![&s[0], &s[1]])
    };
    for ix in list { m.extend(keys(ix)); }
    m.push(AccountMeta::new_readonly(ATA, false));
    Instruction::new_with_bytes(t.pid, &[8, mode, n], m)
}
fn warp(t: &mut T, slots: u64, secs: i64) { let mut c: Clock = t.svm.get_sysvar(); c.slot += slots; c.unix_timestamp += secs; t.svm.set_sysvar(&c); t.svm.warp_to_slot(c.slot); }
fn tokens(t: &T) -> u64 { t.svm.get_account(&hata(t)).map(|x| u64::from_le_bytes(x.data[64..72].try_into().unwrap())).unwrap_or(0) }

#[test]
fn heart_trades_on_pumpswap_after_migration() {
    let mut t = setup();
    let pool = a(t.f["pool"].as_str().unwrap());
    let heart = pda(&[b"heart", t.mint.as_ref()], &t.pid);
    let crank = t.crank.insecure_clone();
    // first tick: observe only (sets ref)
    assert_eq!({ let ix = tick_ix(&t, 3, pool); send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]) }.unwrap(), "");
    // foreign "pool" → rejected
    let fake = Address::new_unique();
    let mut acc = t.svm.get_account(&pool).unwrap(); acc.owner = Address::new_unique(); t.svm.set_account(fake, acc).unwrap();
    assert!({ let ix = tick_ix(&t, 3, fake); send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]) }.unwrap_err().contains("Custom(6005)"));
    // silence → quiet BUY through PumpSwap (wrap SOL → buy_exact_quote_in → unwrap)
    warp(&mut t, 500, 400);
    let v0 = t.svm.get_balance(&heart).unwrap();
    let log = { let ix = tick_ix(&t, 3, pool); send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]) }.unwrap();
    println!("{log}");
    assert!(log.contains("heart:QUIET"), "{log}");
    assert!(tokens(&t) > 0, "heart holds base tokens");
    assert!(t.svm.get_balance(&heart).unwrap() < v0, "SOL spent");
    let wsol = Address::find_program_address(&[heart.as_ref(), SPL.as_ref(), Address::from_str_const("So11111111111111111111111111111111111111112").as_ref()], &ATA).0;
    assert!(t.svm.get_account(&wsol).map(|x| x.lamports == 0).unwrap_or(true), "WSOL ATA closed (unwrapped)");
    // make the heart token-heavy, silence again → quiet SELL through PumpSwap
    let mut h = t.svm.get_account(&heart).unwrap(); h.lamports = SOL / 5; t.svm.set_account(heart, h).unwrap();
    let ha = hata(&t);
    let mut ta = t.svm.get_account(&ha).unwrap();
    let amt = u64::from_le_bytes(ta.data[64..72].try_into().unwrap()) * 100;
    ta.data[64..72].copy_from_slice(&amt.to_le_bytes()); t.svm.set_account(ha, ta).unwrap();
    // the pool needs no change: a sell only moves tokens user → pool
    warp(&mut t, 500, 400);
    let tk0 = tokens(&t);
    let r = { let ix = tick_ix(&t, 3, pool); send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]) };
    let log = match r { Err(e) if e.contains("Custom(6014)") => { let ix = tick_ix(&t, 4, pool); send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]) }.unwrap(), other => other.unwrap() };
    println!("{log}");
    assert!(log.contains("heart:QUIET"), "{log}");
    assert!(tokens(&t) < tk0, "sold some base");
}

#[test]
fn burn_defib_on_pumpswap_after_migration() {
    let mut t = setup();
    let pool = a(t.f["pool"].as_str().unwrap());
    let burn = pda(&[b"burn"], &t.pid);
    let (crank, op) = (t.crank.insecure_clone(), t.op.insecure_clone());
    // this migrated coin plays $DEFIB
    let ix = Instruction::new_with_bytes(t.pid, &[&[2u8][..], t.mint.as_ref()].concat(), vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    t.svm.set_account(burn, Account { lamports: SOL / 10, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let bata = Address::find_program_address(&[burn.as_ref(), SPL.as_ref(), t.mint.as_ref()], &ATA).0;
    let b = t.f["burnBuy"].as_array().unwrap();
    let n = b[4]["keys"].as_array().unwrap().len() as u8;
    let mk = |pool: Address| {
        let mut m = vec![AccountMeta::new(crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false), AccountMeta::new(burn, false),
            AccountMeta::new(t.mint, false), AccountMeta::new(bata, false), AccountMeta::new_readonly(pool, false), AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(SPL, false)];
        for ix in [&b[0], &b[3], &b[4]] { m.extend(keys(ix)); }
        m.push(AccountMeta::new_readonly(ATA, false));
        Instruction::new_with_bytes(t.pid, &[9, 3, n], m)
    };
    let supply = |svm: &LiteSVM| u64::from_le_bytes(svm.get_account(&a(t.f["mint"].as_str().unwrap())).unwrap().data[36..44].try_into().unwrap());
    let s0 = supply(&t.svm);
    let ix = mk(Address::new_unique());
    assert!(send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]).is_err(), "foreign pool rejected");
    let ix = mk(pool);
    let tx = Transaction::new(&[&crank], Message::new(&[cb(1_400_000), ix], Some(&crank.pubkey())), t.svm.latest_blockhash());
    let meta = t.svm.send_transaction(tx).map_err(|f| f.meta.logs.join("\n")).unwrap();
    println!("{}", meta.logs.iter().find(|l| l.contains("burn:")).unwrap());
    let s1 = supply(&t.svm);
    assert!(s1 < s0, "supply burned: {s0} → {s1}");
    assert_eq!(u64::from_le_bytes(t.svm.get_account(&bata).unwrap().data[64..72].try_into().unwrap()), 0);
}

#[test]
fn escrow_swaps_charge_on_pumpswap_for_a_quoted_rebirth() {
    let mut t = setup();
    let e: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/amm-escrow.json")).unwrap()).unwrap();
    for (k, v) in e["accounts"].as_object().unwrap() {
        if t.svm.get_account(&a(k)).is_some() { continue; }
        let data = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap();
        t.svm.set_account(a(k), Account { lamports: v["lamports"].as_u64().unwrap(), data, owner: a(v["owner"].as_str().unwrap()), executable: false, rent_epoch: 0 }).unwrap();
    }
    let pool = a(t.f["pool"].as_str().unwrap());
    let (crank, op, sel) = (t.crank.insecure_clone(), t.op.insecure_clone(), t.sel.insecure_clone());
    let config = pda(&[b"config"], &t.pid);
    // this migrated coin plays the buyback token; rebirths launch quoted in it
    let ix = Instruction::new_with_bytes(t.pid, &[&[2u8][..], t.mint.as_ref()].concat(), vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(config, false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let mut d = vec![11u8]; d.extend(2u64.to_le_bytes());
    send(&mut t.svm, &[Instruction::new_with_bytes(t.pid, &d, vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(config, false)])], &[&op]).unwrap();
    // Rebirth #0 begun with 0.3 SOL of charge
    let (charge, n0) = (pda(&[b"charge"], &t.pid), 0u64.to_le_bytes());
    let (rebirth, escrow) = (pda(&[b"rebirth", &n0], &t.pid), pda(&[b"escrow", &n0], &t.pid));
    assert_eq!(escrow, a(e["escrow"].as_str().unwrap()));
    let rent0 = t.svm.minimum_balance_for_rent_exemption(0);
    t.svm.set_account(charge, Account { lamports: rent0 + 3 * SOL / 10, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let mut d = vec![5u8]; d.extend(Address::new_unique().as_ref()); d.extend([7u8; 32]); d.extend([9u8; 32]);
    for x in [&b"Lab Reborn"[..], &b"LABRB"[..], &b"https://usedefib.com/meta/x.json"[..]] { d.push(x.len() as u8); d.extend(x); }
    send(&mut t.svm, &[Instruction::new_with_bytes(t.pid, &d, vec![AccountMeta::new(crank.pubkey(), true), AccountMeta::new_readonly(sel.pubkey(), true),
        AccountMeta::new(config, false), AccountMeta::new(charge, false), AccountMeta::new(rebirth, false), AccountMeta::new(escrow, false),
        AccountMeta::new_readonly(SYSTEM, false)])], &[&crank, &sel]).unwrap();
    let eata = Address::find_program_address(&[escrow.as_ref(), SPL.as_ref(), t.mint.as_ref()], &ATA).0;
    let b = e["escrowBuy"].as_array().unwrap();
    let n = b[4]["keys"].as_array().unwrap().len() as u8;
    let mk = |pool: Address| {
        let mut m = vec![AccountMeta::new(crank.pubkey(), true), AccountMeta::new_readonly(config, false), AccountMeta::new(rebirth, false),
            AccountMeta::new(escrow, false), AccountMeta::new(t.mint, false), AccountMeta::new(eata, false), AccountMeta::new(pool, false),
            AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(SPL, false)];
        for ix in [&b[0], &b[3], &b[4]] { m.extend(keys(ix)); }
        m.push(AccountMeta::new_readonly(ATA, false));
        Instruction::new_with_bytes(t.pid, &[12, 3, n], m)
    };
    let esc0 = t.svm.get_account(&escrow).unwrap().lamports;
    let ix = mk(Address::new_unique());
    assert!(send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]).is_err(), "foreign pool rejected");
    assert_eq!(t.svm.get_account(&escrow).unwrap().lamports, esc0);
    let ix = mk(pool);
    send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]).expect("escrow swap on PumpSwap");
    assert_eq!(t.svm.get_account(&rebirth).unwrap().data[4], 6, "stage QuoteReady");
    let got = u64::from_le_bytes(t.svm.get_account(&eata).unwrap().data[64..72].try_into().unwrap());
    assert!(got > 0, "escrow holds the buyback token");
    // the escrow kept exactly: base + airdrop reserve + launch reserve + its token account + trade buffer
    let rent = |n: usize| t.svm.minimum_balance_for_rent_exemption(n);
    let keep = rent(0) + 10 * rent(170) + 20_000_000 + rent(170) + 3_000_000;
    let left = t.svm.get_account(&escrow).unwrap().lamports;
    assert!(left <= keep && left + 5_000_000 >= keep, "escrow kept {left}, expected ≈{keep} (ATA rents paid from it)");
    // a second swap is refused (stage moved on)
    let ix = mk(pool);
    assert!(send(&mut t.svm, &[cb(1_400_000), ix], &[&crank]).unwrap_err().contains("6013"));
}
