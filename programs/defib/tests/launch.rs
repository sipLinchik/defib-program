//! discharge_launch against the REAL mainnet pump / pump_fees / Token-2022 / ATA / mayhem programs
//! (.so dumped from mainnet into ../../program-fixtures) with live accounts from tests/fixtures/launch.json.
use base64::Engine;
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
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

fn a(s: &str) -> Address { Address::from_str(s).unwrap() }
fn pda(seeds: &[&[u8]], pid: &Address) -> Address { Address::find_program_address(seeds, pid).0 }
fn kp(hex_secret: &str) -> Keypair { Keypair::try_from(&hex::decode(hex_secret).unwrap()[..]).unwrap() }

#[allow(dead_code)]
struct T { svm: LiteSVM, f: serde_json::Value, pid: Address, auth: Keypair, op: Keypair, sel: Keypair, crank: Keypair, mint: Keypair }

fn params() -> Vec<u8> {
    let mut v = vec![];
    v.extend((SOL / 10).to_le_bytes()); v.extend((50 * SOL).to_le_bytes()); v.extend(600u32.to_le_bytes());
    v.extend(15_000u16.to_le_bytes()); v.extend(8_000u16.to_le_bytes()); v.extend(1_200u32.to_le_bytes());
    v.extend((SOL / 20).to_le_bytes()); v.extend(5_000u16.to_le_bytes()); v.extend(300u16.to_le_bytes());
    v.extend(800u16.to_le_bytes()); v.extend(1_500u16.to_le_bytes()); v.extend(1_000u16.to_le_bytes());
    v.extend(2_000u16.to_le_bytes()); v.extend(75u32.to_le_bytes()); v.extend(150u16.to_le_bytes());
    v.extend(2u16.to_le_bytes()); v.extend(500u16.to_le_bytes()); v.extend(10_000u32.to_le_bytes());
    v.extend(100u16.to_le_bytes());
    v
}

fn send(svm: &mut LiteSVM, ixs: &[Instruction], signers: &[&Keypair]) -> Result<u64, String> {
    let tx = Transaction::new(signers, Message::new(ixs, Some(&signers[0].pubkey())), svm.latest_blockhash());
    let r = svm.send_transaction(tx).map(|m| m.compute_units_consumed).map_err(|f| format!("{:?}\n{}", f.err, f.meta.logs.join("\n")));
    svm.expire_blockhash();
    r
}

fn setup() -> T {
    let f: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/launch.json")).unwrap()).unwrap();
    let mut svm = LiteSVM::new();
    for (id, file) in [("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P", "pump.so"), ("pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ", "pump_fees.so"),
        ("pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA", "pump_amm.so"), ("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb", "token_2022.so"),
        ("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL", "ata.so"), ("MAyhSmzXzV1pTf7LsNkrNwkWKTo4ougAJ1PPg47MD4e", "mayhem.so"),
        ("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA", "spl_token.so")] {
        svm.add_program(a(id), &std::fs::read(format!("{FIX}/{file}")).unwrap()).unwrap();
    }
    for (k, v) in f["accounts"].as_object().unwrap() {
        let data = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap();
        svm.set_account(a(k), Account { lamports: v["lamports"].as_u64().unwrap(), data, owner: a(v["owner"].as_str().unwrap()), executable: false, rent_epoch: 0 }).unwrap();
    }
    let pid = a(f["programId"].as_str().unwrap());
    svm.add_program(pid, &std::fs::read(SO).expect("build defib.so first")).unwrap();
    let auth = Keypair::new();
    let pd = Address::find_program_address(&[pid.as_ref()], &LOADER).0;
    let mut acc = svm.get_account(&pd).unwrap();
    acc.data[12] = 1; acc.data[13..45].copy_from_slice(auth.pubkey().as_ref());
    svm.set_account(pd, acc).unwrap();
    let (op, sel, crank) = (Keypair::new(), Keypair::new(), Keypair::new());
    for k in [&auth, &op, &sel, &crank] { svm.airdrop(&k.pubkey(), 10 * SOL).unwrap(); }
    let mint = kp(f["mintSecret"].as_str().unwrap());
    // initialize
    let mut d = vec![0u8]; d.extend(op.pubkey().as_ref()); d.extend(sel.pubkey().as_ref()); d.extend(params());
    let ix = Instruction::new_with_bytes(pid, &d, vec![
        AccountMeta::new(auth.pubkey(), true), AccountMeta::new(pda(&[b"config"], &pid), false),
        AccountMeta::new(pda(&[b"charge"], &pid), false), AccountMeta::new(pda(&[b"burn"], &pid), false),
        AccountMeta::new_readonly(pd, false), AccountMeta::new_readonly(SYSTEM, false)]);
    send(&mut svm, &[ix], &[&auth]).unwrap();
    T { svm, f, pid, auth, op, sel, crank, mint }
}

fn begin(t: &mut T, charge_sol: u64) { begin_with(t, charge_sol, Address::new_unique(), [9u8; 32]); }

fn begin_with(t: &mut T, charge_sol: u64, original: Address, root: [u8; 32]) {
    let charge = pda(&[b"charge"], &t.pid);
    let rent0 = t.svm.minimum_balance_for_rent_exemption(0);
    t.svm.set_account(charge, Account { lamports: rent0 + charge_sol, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let mut d = vec![5u8];
    d.extend(original.as_ref()); d.extend([7u8; 32]); d.extend(root);
    for s in [&b"GATO Reborn"[..], &b"GATOREBORN"[..], &b"https://usedefib.com/meta/0.json"[..]] { d.push(s.len() as u8); d.extend(s); }
    let n0 = 0u64.to_le_bytes();
    let ix = Instruction::new_with_bytes(t.pid, &d, vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(t.sel.pubkey(), true),
        AccountMeta::new(pda(&[b"config"], &t.pid), false), AccountMeta::new(charge, false),
        AccountMeta::new(pda(&[b"rebirth", &n0], &t.pid), false), AccountMeta::new(pda(&[b"escrow", &n0], &t.pid), false),
        AccountMeta::new_readonly(SYSTEM, false)]);
    let (crank, sel) = (t.crank.insecure_clone(), t.sel.insecure_clone());
    send(&mut t.svm, &[ix], &[&crank, &sel]).unwrap();
}

fn seg(t: &T, name: &str) -> Vec<AccountMeta> {
    t.f["ixs"][name]["keys"].as_array().unwrap().iter().map(|k| {
        let p = a(k["pubkey"].as_str().unwrap());
        // the only real signers are the crank (payer) and the mint; escrow signs via PDA inside CPI
        let signer = k["signer"].as_bool().unwrap() && p == t.mint.pubkey();
        if k["writable"].as_bool().unwrap() { AccountMeta { pubkey: p, is_signer: signer, is_writable: true } } else { AccountMeta { pubkey: p, is_signer: signer, is_writable: false } }
    }).collect()
}

fn launch_ix(t: &T, tweak: impl Fn(&mut Vec<AccountMeta>)) -> Instruction {
    let n0 = 0u64.to_le_bytes();
    let mint = t.mint.pubkey();
    let mut metas = vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(pda(&[b"rebirth", &n0], &t.pid), false), AccountMeta::new(pda(&[b"escrow", &n0], &t.pid), false),
        AccountMeta::new(mint, true), AccountMeta::new(pda(&[b"heart", mint.as_ref()], &t.pid), false),
        AccountMeta::new(pda(&[b"heart_state", mint.as_ref()], &t.pid), false), AccountMeta::new_readonly(pda(&[b"burn"], &t.pid), false),
        AccountMeta::new_readonly(SYSTEM, false)];
    for s in ["createV2", "createSharing", "updateShares", "ata", "buy"] { metas.extend(seg(t, s)); }
    tweak(&mut metas);
    let mut d = vec![6u8]; d.extend(1u64.to_le_bytes());
    Instruction::new_with_bytes(t.pid, &d, metas)
}

#[test]
fn launch_creates_locks_buys_and_funds_heart() {
    let mut t = setup();
    begin(&mut t, SOL / 2);
    let n0 = 0u64.to_le_bytes();
    let escrow = pda(&[b"escrow", &n0], &t.pid);
    let heart = pda(&[b"heart", t.mint.pubkey().as_ref()], &t.pid);
    let escrow_before = t.svm.get_balance(&escrow).unwrap();
    let ix = launch_ix(&t, |_| {});
    let (crank, mint) = (t.crank.insecure_clone(), t.mint.insecure_clone());
    let cu = send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank, &mint]).unwrap();
    println!("discharge_launch CU = {cu}");

    // rebirth advanced
    let rb = t.svm.get_account(&pda(&[b"rebirth", &n0], &t.pid)).unwrap();
    assert_eq!(rb.data[4], 2, "stage Launched");
    // sharing config locked to heart/burn 80/20 (verified in-program too)
    let sc = t.svm.get_account(&a(t.f["sharing"].as_str().unwrap())).unwrap();
    assert_eq!(sc.data[75], 1, "admin revoked");
    assert_eq!(&sc.data[80..112], heart.as_ref());
    // escrow holds the bought tokens for the airdrop
    let ata = t.svm.get_account(&a(t.f["escrowAta"].as_str().unwrap())).unwrap();
    let tokens = u64::from_le_bytes(ata.data[64..72].try_into().unwrap());
    assert!(tokens > 0, "bought tokens");
    let heart_bal = t.svm.get_balance(&heart).unwrap();
    let escrow_after = t.svm.get_balance(&escrow).unwrap();
    println!("escrow {escrow_before} → {escrow_after} (reserve); heart vault {heart_bal}; tokens {tokens}");
    assert!(heart_bal > SOL / 10, "heart capital funded: {heart_bal}");
    assert!(escrow_after < SOL / 20, "escrow keeps only the airdrop reserve");

    // replay is impossible
    let ix = launch_ix(&t, |_| {});
    assert!(send(&mut t.svm, &[ix], &[&crank, &mint]).unwrap_err().contains("Custom(6013)"));
}

#[test]
fn launch_rejects_foreign_programs_and_accounts() {
    let mut t = setup();
    begin(&mut t, SOL / 2);
    let (crank, mint) = (t.crank.insecure_clone(), t.mint.insecure_clone());
    let escrow = pda(&[b"escrow", &0u64.to_le_bytes()], &t.pid);
    let before = t.svm.get_balance(&escrow).unwrap();
    // fake "pump" program at the create_v2 target slot
    let fake = Keypair::new().pubkey();
    let ix = launch_ix(&t, |m| m[9 + 15].pubkey = fake);
    assert!(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank, &mint]).unwrap_err().contains("Custom(6012)"));
    // attacker's wallet as buy "user" (tokens would go elsewhere)
    let att = Keypair::new().pubkey();
    let ix = launch_ix(&t, |m| m[9 + 16 + 13 + 19 + 6 + 6].pubkey = att);
    assert!(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank, &mint]).is_err());
    // fake heart vault
    let ix = launch_ix(&t, |m| m[5].pubkey = att);
    assert!(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank, &mint]).unwrap_err().contains("Custom(6005)"));
    assert_eq!(t.svm.get_balance(&escrow).unwrap(), before, "failed launches never move escrow funds");
}

fn solana_compute_budget(units: u32) -> Instruction {
    let mut d = vec![2u8]; d.extend(units.to_le_bytes());
    Instruction::new_with_bytes(Address::from_str_const("ComputeBudget111111111111111111111111111111"), &d, vec![])
}

// ---------------- airdrop ----------------
use sha2::{Digest, Sha256};
const SPL: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const T22: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ATA: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

fn list_bytes(rs: &[(Address, u16)]) -> Vec<u8> {
    let mut v = vec![rs.len() as u8];
    for (a, b) in rs { v.extend(a.as_ref()); v.extend(b.to_le_bytes()); }
    v
}
fn holding(svm: &mut LiteSVM, original: &Address, owner: &Address, amount: u64) -> Address {
    let acc = Address::new_unique();
    let mut d = vec![0u8; 165];
    d[0..32].copy_from_slice(original.as_ref()); d[32..64].copy_from_slice(owner.as_ref());
    d[64..72].copy_from_slice(&amount.to_le_bytes()); d[108] = 1;
    svm.set_account(acc, Account { lamports: 2_039_280, data: d, owner: SPL, executable: false, rent_epoch: 0 }).unwrap();
    acc
}
fn ata_of(owner: &Address, mint: &Address) -> Address { Address::find_program_address(&[owner.as_ref(), T22.as_ref(), mint.as_ref()], &ATA).0 }

fn airdrop_ix(t: &T, list: &[(Address, u16)], holdings: &[Address]) -> Instruction {
    let n0 = 0u64.to_le_bytes();
    let mint = t.mint.pubkey();
    let escrow = pda(&[b"escrow", &n0], &t.pid);
    let mut metas = vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(pda(&[b"rebirth", &n0], &t.pid), false), AccountMeta::new(escrow, false),
        AccountMeta::new_readonly(mint, false), AccountMeta::new(ata_of(&escrow, &mint), false),
        AccountMeta::new(pda(&[b"heart", mint.as_ref()], &t.pid), false), AccountMeta::new_readonly(T22, false),
        AccountMeta::new_readonly(ATA, false), AccountMeta::new_readonly(SYSTEM, false)];
    for ((o, _), h) in list.iter().zip(holdings) {
        metas.push(AccountMeta::new_readonly(*o, false)); metas.push(AccountMeta::new(ata_of(o, &mint), false)); metas.push(AccountMeta::new_readonly(*h, false));
    }
    let mut d = vec![7u8]; d.extend(list_bytes(list));
    Instruction::new_with_bytes(t.pid, &d, metas)
}

fn launched(t: &mut T, list: &[(Address, u16)], original: Address) {
    let root: [u8; 32] = Sha256::digest(list_bytes(list)).into();
    begin_with(t, SOL / 2, original, root);
    let ix = launch_ix(t, |_| {});
    let (crank, mint) = (t.crank.insecure_clone(), t.mint.insecure_clone());
    send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank, &mint]).unwrap();
}

#[test]
fn airdrop_follows_committed_list_to_real_holders() {
    let mut t = setup();
    let original = Address::new_unique();
    let rs: Vec<(Address, u16)> = vec![(Address::new_unique(), 5_000), (Address::new_unique(), 3_000), (Address::new_unique(), 2_000)];
    launched(&mut t, &rs, original);
    let holds: Vec<Address> = rs.iter().map(|(o, _)| holding(&mut t.svm, &original, o, 1_000)).collect();
    let crank = t.crank.insecure_clone();
    let mint = t.mint.pubkey();
    let escrow = pda(&[b"escrow", &0u64.to_le_bytes()], &t.pid);
    let total = u64::from_le_bytes(t.svm.get_account(&ata_of(&escrow, &mint)).unwrap().data[64..72].try_into().unwrap());
    let heart = pda(&[b"heart", mint.as_ref()], &t.pid);
    let heart0 = t.svm.get_balance(&heart).unwrap();

    // tampered list (different shares) → rejected
    let mut bad = rs.clone(); bad[0].1 = 7_000; bad[2].1 = 0;
    assert!({ let ix = airdrop_ix(&t, &bad, &holds); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) }.unwrap_err().contains("Custom(6007)"));
    // swapped recipient (attacker) → rejected by root
    let mut swapped = rs.clone(); swapped[1].0 = Address::new_unique();
    let mut h2 = holds.clone(); h2[1] = holding(&mut t.svm, &original, &swapped[1].0, 1);
    assert!({ let ix = airdrop_ix(&t, &swapped, &h2); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) }.unwrap_err().contains("Custom(6007)"));
    // recipient whose "holding" is of another coin → rejected
    let mut h3 = holds.clone(); h3[2] = holding(&mut t.svm, &Address::new_unique(), &rs[2].0, 1_000);
    assert!({ let ix = airdrop_ix(&t, &rs, &h3); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) }.unwrap_err().contains("Custom(6007)"));

    let cu = { let ix = airdrop_ix(&t, &rs, &holds); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) }.unwrap();
    println!("airdrop(3) CU = {cu}");
    let got: Vec<u64> = rs.iter().map(|(o, _)| u64::from_le_bytes(t.svm.get_account(&ata_of(o, &mint)).unwrap().data[64..72].try_into().unwrap())).collect();
    assert_eq!(got.iter().sum::<u64>(), total, "all tokens distributed");
    assert_eq!(got[0], total / 2);
    assert_eq!(got[1], total * 3 / 10);
    assert_eq!(t.svm.get_balance(&escrow).unwrap_or(0), 0, "escrow emptied");
    assert!(t.svm.get_balance(&heart).unwrap() > heart0, "unused reserve went to the heart");
    assert_eq!(t.svm.get_account(&pda(&[b"rebirth", &0u64.to_le_bytes()], &t.pid)).unwrap().data[4], 5, "stage Done");
    // replay
    assert!({ let ix = airdrop_ix(&t, &rs, &holds); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) }.unwrap_err().contains("Custom(6013)"));
}

// ---------------- heart_tick on the real curve ----------------
use solana_clock::Clock;

fn warp(t: &mut T, slots: u64, secs: i64) {
    let mut c: Clock = t.svm.get_sysvar();
    c.slot += slots; c.unix_timestamp += secs;
    t.svm.set_sysvar(&c);
    t.svm.warp_to_slot(c.slot);
}
fn seg_signer(t: &T, name: &str, signer: &Address) -> Vec<AccountMeta> {
    t.f["ixs"][name]["keys"].as_array().unwrap().iter().map(|k| {
        let p = a(k["pubkey"].as_str().unwrap());
        AccountMeta { pubkey: p, is_signer: k["signer"].as_bool().unwrap() && &p == signer, is_writable: k["writable"].as_bool().unwrap() }
    }).collect()
}
fn trader(t: &T) -> Keypair { kp(t.f["traderSecret"].as_str().unwrap()) }
fn trader_buy(t: &mut T, lamports: u64) {
    let tr = trader(t);
    t.svm.airdrop(&tr.pubkey(), lamports + SOL).unwrap();
    let ata = Instruction::new_with_bytes(ATA, &[1], seg_signer(t, "traderAta", &tr.pubkey()));
    let mut d = vec![56, 252, 116, 8, 158, 223, 205, 95]; d.extend(lamports.to_le_bytes()); d.extend(1u64.to_le_bytes()); d.extend([0u8, 0]);
    let buy = Instruction::new_with_bytes(a("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P"), &d, seg_signer(t, "traderBuy", &tr.pubkey()));
    send(&mut t.svm, &[solana_compute_budget(1_400_000), ata, buy], &[&tr]).unwrap();
}
fn trader_tokens(t: &T) -> u64 { t.svm.get_account(&a(t.f["traderAta"].as_str().unwrap())).map(|x| u64::from_le_bytes(x.data[64..72].try_into().unwrap())).unwrap_or(0) }
fn trader_sell(t: &mut T, tokens: u64) {
    let tr = trader(t);
    let mut d = vec![51, 230, 133, 164, 1, 127, 131, 173]; d.extend(tokens.to_le_bytes()); d.extend(0u64.to_le_bytes());
    let sell = Instruction::new_with_bytes(a("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P"), &d, seg_signer(t, "traderSell", &tr.pubkey()));
    send(&mut t.svm, &[solana_compute_budget(1_400_000), sell], &[&tr]).unwrap();
}
fn tick_ix(t: &T, mode: u8, tweak: impl Fn(&mut Vec<AccountMeta>)) -> Instruction {
    let mint = t.mint.pubkey();
    let heart = pda(&[b"heart", mint.as_ref()], &t.pid);
    let mut m = vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(pda(&[b"heart_state", mint.as_ref()], &t.pid), false), AccountMeta::new(heart, false),
        AccountMeta::new(mint, false), AccountMeta::new(ata_of(&heart, &mint), false),
        AccountMeta::new_readonly(a(t.f["ixs"]["createV2"]["keys"][2]["pubkey"].as_str().unwrap()), false),
        AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(T22, false)];
    if mode == 1 { m.extend(seg_signer(t, "heartAta", &Address::default())); m.extend(seg_signer(t, "heartBuy", &Address::default())); m.push(AccountMeta::new_readonly(ATA, false)); }
    else { m.extend(seg_signer(t, "heartSell", &Address::default())); }
    tweak(&mut m);
    Instruction::new_with_bytes(t.pid, &[8, mode], m)
}
fn tick(t: &mut T, mode: u8) -> Result<String, String> {
    let ix = tick_ix(t, mode, |_| {});
    let crank = t.crank.insecure_clone();
    let tx = Transaction::new(&[&crank], Message::new(&[solana_compute_budget(1_400_000), ix], Some(&crank.pubkey())), t.svm.latest_blockhash());
    let r = t.svm.send_transaction(tx).map(|m| m.logs.iter().find(|l| l.contains("heart:")).cloned().unwrap_or_default())
        .map_err(|f| format!("{:?}\n{}", f.err, f.meta.logs.join("\n")));
    t.svm.expire_blockhash();
    r
}
fn hs_u64(t: &T, o: usize) -> u64 {
    let mint = t.mint.pubkey();
    u64::from_le_bytes(t.svm.get_account(&pda(&[b"heart_state", mint.as_ref()], &t.pid)).unwrap().data[o..o + 8].try_into().unwrap())
}

#[test]
fn heart_dip_buy_burn_strength_sell_quiet() {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique());
    let mint = t.mint.pubkey();
    let heart = pda(&[b"heart", mint.as_ref()], &t.pid);
    let keep = t.svm.minimum_balance_for_rent_exemption(0) + t.svm.minimum_balance_for_rent_exemption(170) + 3_000_000;

    trader_buy(&mut t, 3 * SOL);
    warp(&mut t, 10, 5);
    assert_eq!(tick(&mut t, 1).unwrap(), "", "first tick only observes (sets ref)");
    let crank_before = t.svm.get_balance(&t.crank.pubkey()).unwrap();

    // dump → dip
    warp(&mut t, 10, 5);
    let tk = trader_tokens(&t); trader_sell(&mut t, tk * 6 / 10);
    let e = tick(&mut t, 2).unwrap_err();
    assert!(e.contains("Custom(6014)"), "decision is BUY, sell segment rejected: {e}");
    let log = tick(&mut t, 1).unwrap();
    println!("{log}");
    assert!(log.contains("heart:DIP_BUY"), "{log}");
    assert!(hs_u64(&t, 115) > 0, "burned tokens recorded");
    let heart_tokens = u64::from_le_bytes(t.svm.get_account(&ata_of(&heart, &mint)).unwrap().data[64..72].try_into().unwrap());
    assert!(heart_tokens > 0);
    let crank_after = t.svm.get_balance(&t.crank.pubkey()).unwrap();
    assert!(crank_after + 5_000 >= crank_before + 10_000 - 5_000, "crank compensated (net of its tx fee)");
    // immediate repeat: cooldown → observation only
    assert_eq!(tick(&mut t, 1).unwrap(), "");

    // pump → strength sell
    warp(&mut t, 10, 5);
    trader_buy(&mut t, 4 * SOL);
    let v0 = t.svm.get_balance(&heart).unwrap();
    let log = tick(&mut t, 2).unwrap();
    println!("{log}");
    assert!(log.contains("heart:STRENGTH_SELL"), "{log}");
    assert!(t.svm.get_balance(&heart).unwrap() > v0, "sell refilled SOL");

    // silence while the price is still far above ref: strength keeps priority over quiet
    warp(&mut t, 500, 400);
    let log = tick(&mut t, 2).unwrap();
    assert!(log.contains("heart:STRENGTH_SELL"), "{log}");
    assert!(t.svm.get_balance(&heart).unwrap() >= keep, "vault never below its reserve");
}

#[test]
fn heart_quiet_trade_after_silence() {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique());
    let heart = pda(&[b"heart", t.mint.pubkey().as_ref()], &t.pid);
    trader_buy(&mut t, SOL);
    warp(&mut t, 10, 5);
    assert_eq!(tick(&mut t, 1).unwrap(), "");      // ref = price
    warp(&mut t, 500, 400);                        // 400 s of silence > quiet_secs (75)
    let log = tick(&mut t, 1).unwrap();            // heart holds no tokens yet → quiet buy
    println!("{log}");
    assert!(log.contains("heart:QUIET"), "{log}");
    assert!(hs_u64(&t, 107) == 1, "quiet counter");
    let keep = t.svm.minimum_balance_for_rent_exemption(0) + t.svm.minimum_balance_for_rent_exemption(170) + 3_000_000;
    assert!(t.svm.get_balance(&heart).unwrap() >= keep);
}

#[test]
fn heart_rejects_foreign_accounts_and_respects_pause() {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique());
    let mint = t.mint.pubkey();
    let heart = pda(&[b"heart", mint.as_ref()], &t.pid);
    trader_buy(&mut t, 3 * SOL);
    warp(&mut t, 10, 5);
    tick(&mut t, 1).unwrap();
    warp(&mut t, 10, 5);
    let tk = trader_tokens(&t); trader_sell(&mut t, tk * 6 / 10);
    let before = t.svm.get_balance(&heart).unwrap();
    let crank = t.crank.insecure_clone();
    let att = Keypair::new().pubkey();
    for (i, label) in [(9 + 6 + 6, "buyer = attacker"), (6, "fake curve"), (5, "foreign heart ATA"), (3, "foreign vault")] {
        let ix = tick_ix(&t, 1, |m| m[i].pubkey = att);
        let r = send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]);
        assert!(r.is_err(), "{label} must fail");
    }
    assert_eq!(t.svm.get_balance(&heart).unwrap(), before, "heart vault untouched by rejected ticks");
    // pause
    let op = t.op.insecure_clone();
    let ix = Instruction::new_with_bytes(t.pid, &[3, 1], vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    assert!(tick(&mut t, 1).unwrap_err().contains("Custom(6004)"));
}

// ---------------- burn_defib ----------------
fn burn_ix(t: &T, tweak: impl Fn(&mut Vec<AccountMeta>)) -> Instruction {
    let mint = t.mint.pubkey();
    let burn = pda(&[b"burn"], &t.pid);
    let mut m = vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(burn, false), AccountMeta::new(mint, false), AccountMeta::new(ata_of(&burn, &mint), false),
        AccountMeta::new_readonly(a(t.f["ixs"]["createV2"]["keys"][2]["pubkey"].as_str().unwrap()), false),
        AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(T22, false)];
    m.extend(seg_signer(t, "burnAta", &Address::default()));
    m.extend(seg_signer(t, "burnBuy", &Address::default()));
    m.push(AccountMeta::new_readonly(ATA, false));
    tweak(&mut m);
    Instruction::new_with_bytes(t.pid, &[9, 1], m)
}
fn supply(t: &T) -> u64 { u64::from_le_bytes(t.svm.get_account(&t.mint.pubkey()).unwrap().data[36..44].try_into().unwrap()) }

#[test]
fn burn_defib_buys_and_burns_only_the_set_defib_mint() {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique()); // this coin plays $DEFIB
    let burn = pda(&[b"burn"], &t.pid);
    let rent0 = t.svm.minimum_balance_for_rent_exemption(0);
    let crank = t.crank.insecure_clone();
    // burn vault gets its 20% share (simulated)
    let bal = t.svm.get_balance(&burn).unwrap();
    t.svm.set_account(burn, Account { lamports: bal + SOL / 10, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    // $DEFIB not set yet → refused
    let ix = burn_ix(&t, |_| {});
    assert!(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]).unwrap_err().contains("Custom(6007)"));
    let op = t.op.insecure_clone();
    let ix = Instruction::new_with_bytes(t.pid, &[&[2u8][..], t.mint.pubkey().as_ref()].concat(), vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    // attacker as buyer → refused, vault untouched
    let before = t.svm.get_balance(&burn).unwrap();
    let att = Keypair::new().pubkey();
    let ix = burn_ix(&t, |m| m[8 + 6 + 6].pubkey = att);
    assert!(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]).is_err());
    assert_eq!(t.svm.get_balance(&burn).unwrap(), before);
    // real burn
    let s0 = supply(&t);
    let tx = Transaction::new(&[&crank], Message::new(&[solana_compute_budget(1_400_000), burn_ix(&t, |_| {})], Some(&crank.pubkey())), t.svm.latest_blockhash());
    let meta = t.svm.send_transaction(tx).map_err(|f| f.meta.logs.join("\n")).unwrap();
    t.svm.expire_blockhash();
    let line = meta.logs.iter().find(|l| l.contains("burn:")).cloned().unwrap();
    println!("{line}  CU={}", meta.compute_units_consumed);
    let s1 = supply(&t);
    assert!(s1 < s0, "supply decreased: {s0} → {s1}");
    assert_eq!(u64::from_le_bytes(t.svm.get_account(&ata_of(&burn, &t.mint.pubkey())).unwrap().data[64..72].try_into().unwrap()), 0, "nothing left unburned");
    assert!(t.svm.get_balance(&burn).unwrap() >= rent0, "vault stays rent-exempt");
    // vault now below the minimum → refused (no dust trades)
    let ix = burn_ix(&t, |_| {});
    assert!(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]).unwrap_err().contains("Custom(6011)"));
}

// ---------------- init_heart ----------------
fn init_heart_ix(t: &T, sharing: Address) -> Instruction {
    let mint = t.mint.pubkey();
    Instruction::new_with_bytes(t.pid, &[10], vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new_readonly(mint, false), AccountMeta::new_readonly(sharing, false),
        AccountMeta::new(pda(&[b"heart", mint.as_ref()], &t.pid), false), AccountMeta::new(pda(&[b"heart_state", mint.as_ref()], &t.pid), false),
        AccountMeta::new_readonly(SYSTEM, false)])
}

#[test]
fn init_heart_only_for_coins_locked_to_our_heart_and_burn() {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique());
    let crank = t.crank.insecure_clone();
    let sharing = a(t.f["sharing"].as_str().unwrap());
    // already has a heart (created at launch)
    let ix = init_heart_ix(&t, sharing);
    assert!(send(&mut t.svm, &[ix], &[&crank]).unwrap_err().contains("Custom(6009)"));
    // remove heart state → init_heart recreates it from the locked sharing config
    let hs = pda(&[b"heart_state", t.mint.pubkey().as_ref()], &t.pid);
    t.svm.set_account(hs, Account { lamports: 0, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let ix = init_heart_ix(&t, sharing);
    send(&mut t.svm, &[ix], &[&crank]).unwrap();
    assert_eq!(t.svm.get_account(&hs).unwrap().data[0], 0xD3);
    // a forged "sharing config" (right data, wrong owner/address) is rejected
    let mut forged = t.svm.get_account(&sharing).unwrap();
    forged.owner = Address::new_unique();
    let fake = Address::new_unique();
    t.svm.set_account(fake, forged).unwrap();
    t.svm.set_account(hs, Account { lamports: 0, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let ix = init_heart_ix(&t, fake);
    assert!(send(&mut t.svm, &[ix], &[&crank]).unwrap_err().contains("Custom(6005)"));
    // shares not exactly ours (attacker 80%) → rejected
    let mut d = t.svm.get_account(&sharing).unwrap();
    d.data[80..112].copy_from_slice(Address::new_unique().as_ref());
    t.svm.set_account(sharing, d).unwrap();
    let ix = init_heart_ix(&t, sharing);
    assert!(send(&mut t.svm, &[ix], &[&crank]).unwrap_err().contains("Custom(6007)"));
}

// ---------------- features + burn of held $DEFIB (mode 4) ----------------
fn features_ix(t: &T, signer: &Address, bits: u64) -> Instruction {
    let mut d = vec![11u8]; d.extend(bits.to_le_bytes());
    Instruction::new_with_bytes(t.pid, &d, vec![AccountMeta::new_readonly(*signer, true), AccountMeta::new(pda(&[b"config"], &t.pid), false)])
}

#[test]
fn features_operator_only_and_burn_held_gated() {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique()); // this coin plays $DEFIB
    let (op, crank) = (t.op.insecure_clone(), t.crank.insecure_clone());
    let att = Keypair::new(); t.svm.airdrop(&att.pubkey(), SOL).unwrap();
    // set_defib_mint
    let ix = Instruction::new_with_bytes(t.pid, &[&[2u8][..], t.mint.pubkey().as_ref()].concat(), vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    // burn vault holds some $DEFIB (as fee shares of quote-pair coins would deliver)
    let burn = pda(&[b"burn"], &t.pid);
    let bata = ata_of(&burn, &t.mint.pubkey());
    let mut tmpl = t.svm.get_account(&a(t.f["escrowAta"].as_str().unwrap())).unwrap();
    tmpl.data[32..64].copy_from_slice(burn.as_ref());
    tmpl.data[64..72].copy_from_slice(&5_000_000_000u64.to_le_bytes());
    t.svm.set_account(bata, tmpl).unwrap();
    let held_ix = |t: &T| Instruction::new_with_bytes(t.pid, &[9, 4], vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new_readonly(burn, false), AccountMeta::new(t.mint.pubkey(), false), AccountMeta::new(bata, false),
        AccountMeta::new_readonly(T22, false)]);
    // flag off → refused
    let ix = held_ix(&t);
    assert!(send(&mut t.svm, &[ix], &[&crank]).unwrap_err().contains("Custom(6013)"), "feature off");
    // attacker / selector cannot set features; unknown bits rejected
    let ix = features_ix(&t, &att.pubkey(), 1);
    assert!(send(&mut t.svm, &[ix], &[&att]).unwrap_err().contains("Custom(6000)"));
    let ix = features_ix(&t, &op.pubkey(), 1 << 5);
    assert!(send(&mut t.svm, &[ix], &[&op]).unwrap_err().contains("Custom(6002)"));
    let ix = features_ix(&t, &op.pubkey(), 1);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    // flag on → burns everything held, supply drops by exactly that
    let s0 = supply(&t);
    let ix = held_ix(&t);
    send(&mut t.svm, &[ix], &[&crank]).unwrap();
    assert_eq!(s0 - supply(&t), 5_000_000_000);
    assert_eq!(u64::from_le_bytes(t.svm.get_account(&bata).unwrap().data[64..72].try_into().unwrap()), 0);
    // nothing left → refused (no empty txs)
    let ix = held_ix(&t);
    assert!(send(&mut t.svm, &[ix], &[&crank]).unwrap_err().contains("Custom(6011)"));
}
