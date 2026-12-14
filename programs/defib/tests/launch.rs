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

fn holding_in(svm: &mut LiteSVM, mint: &Address, owner: &Address, amount: u64, token_prog: Address) -> Address {
    let acc = holding(svm, mint, owner, amount);
    let mut x = svm.get_account(&acc).unwrap(); x.owner = token_prog; svm.set_account(acc, x).unwrap();
    acc
}

/// batch of the airdrop: full list in data (root check), accounts only for recipients start..start+k
fn airdrop_batch_ix(t: &T, list: &[(Address, u16)], holdings: &[Address], start: usize, k: usize) -> Instruction {
    let mut ix = airdrop_ix(t, &list[start..start + k], &holdings[start..start + k]);
    ix.data = vec![7u8]; ix.data.extend(list_bytes(list)); ix.data.push(start as u8);
    ix
}

/// "Hold $DEFIB, get every revival": 20 recipients = top-10 of the original + top-10 $DEFIB holders. A recipient's
/// holding may be of the original coin OR of the set $DEFIB mint; anything else is refused. 20 × 3 accounts exceed
/// the 64-account lock limit of one mainnet tx, so the airdrop runs in batches with on-chain progress.
#[test]
fn airdrop_20_recipients_original_and_defib_holders() {
    let mut t = setup();
    let original = Address::new_unique();
    let defib = Address::new_unique();
    // uneven shares summing to 10_000 (the server caps one wallet at 25%)
    let mut rs: Vec<(Address, u16)> = (0..20).map(|i| (Address::new_unique(), if i == 0 { 2_500 } else if i < 10 { 400 } else { 390 })).collect();
    let s: u32 = rs.iter().map(|r| r.1 as u32).sum(); rs[19].1 += (10_000 - s) as u16;
    launched(&mut t, &rs, original);
    // even = original holder (SPL token account), odd = $DEFIB holder (Token-2022 account, as pump mints are)
    let holds: Vec<Address> = rs.iter().enumerate().map(|(i, (o, _))| if i % 2 == 0 { holding(&mut t.svm, &original, o, 1_000) }
        else { holding_in(&mut t.svm, &defib, o, 5_000, T22) }).collect();
    let crank = t.crank.insecure_clone();
    let mint = t.mint.pubkey();
    let escrow = pda(&[b"escrow", &0u64.to_le_bytes()], &t.pid);
    let total = u64::from_le_bytes(t.svm.get_account(&ata_of(&escrow, &mint)).unwrap().data[64..72].try_into().unwrap());
    let run = |t: &mut T, list: &[(Address, u16)], h: &[Address], start: usize, k: usize| {
        let ix = airdrop_batch_ix(t, list, h, start, k); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) };
    let err = |r: Result<u64, String>, want: &str| { let e = r.unwrap_err(); assert!(e.contains(want), "want {want}: {e}"); };

    // all 20 in one tx: 72 accounts > 64 locks (mainnet: increase_tx_account_lock_limit inactive)
    err({ let ix = airdrop_ix(&t, &rs, &holds); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) }, "TooManyAccountLocks");
    // $DEFIB mint not set yet → a $DEFIB holding is just "another coin" → refused
    err(run(&mut t, &rs, &holds, 0, 10), "Custom(6007)");
    let op = t.op.insecure_clone();
    let ix = Instruction::new_with_bytes(t.pid, &[&[2u8][..], defib.as_ref()].concat(), vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    // wrong mint (neither original nor $DEFIB) → refused
    let mut h = holds.clone(); h[7] = holding_in(&mut t.svm, &Address::new_unique(), &rs[7].0, 5_000, T22);
    err(run(&mut t, &rs, &h, 0, 10), "Custom(6007)");
    // $DEFIB account of somebody else → refused
    let mut h = holds.clone(); h[5] = holding_in(&mut t.svm, &defib, &Address::new_unique(), 5_000, T22);
    err(run(&mut t, &rs, &h, 0, 10), "Custom(6007)");
    // empty $DEFIB account → refused
    let mut h = holds.clone(); h[3] = holding_in(&mut t.svm, &defib, &rs[3].0, 0, T22);
    err(run(&mut t, &rs, &h, 0, 10), "Custom(6007)");
    // a "token account" of a foreign program → refused
    let mut h = holds.clone(); h[1] = holding_in(&mut t.svm, &defib, &rs[1].0, 5_000, Address::new_unique());
    err(run(&mut t, &rs, &h, 0, 10), "Custom(6006)");
    // skipping ahead (start ≠ progress) → refused; start past the end → refused
    err(run(&mut t, &rs, &holds, 10, 10), "Custom(6007)");
    let mut ix = airdrop_batch_ix(&t, &rs, &holds, 0, 10); *ix.data.last_mut().unwrap() = 20;
    err(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]), "InvalidInstructionData");
    // the server's read-only probe: 11 recipients, no recipient accounts → NotEnoughAccountKeys (old program: InvalidInstructionData)
    let mut probe = airdrop_ix(&t, &[], &[]); probe.data = [&[7u8, 11][..], &[0u8; 11 * 34][..]].concat();
    err(send(&mut t.svm, &[probe], &[&crank]), "NotEnoughAccountKeys");
    // 21 recipients → refused by the program limit
    let mut r21 = rs.clone(); r21.push((Address::new_unique(), 0));
    let mut h21 = holds.clone(); h21.push(holding(&mut t.svm, &original, &r21[20].0, 1));
    err(run(&mut t, &r21, &h21, 0, 10), "InvalidInstructionData");

    // tx size of a 10-recipient batch with the per-rebirth ALT (all non-program accounts in the table)
    let ix = airdrop_batch_ix(&t, &rs, &holds, 10, 10);
    let progs = [t.pid, Address::from_str_const("ComputeBudget111111111111111111111111111111")];
    let alt = solana_message::AddressLookupTableAccount { key: Address::new_unique(),
        addresses: ix.accounts.iter().map(|m| m.pubkey).filter(|k| *k != crank.pubkey() && !progs.contains(k)).collect() };
    let m = solana_message::v0::Message::try_compile(&crank.pubkey(), &[solana_compute_budget(1_400_000), ix], &[alt], t.svm.latest_blockhash()).unwrap();
    let size = 1 + 64 + solana_message::VersionedMessage::V0(m).serialize().len();
    println!("airdrop batch(10 of 20) v0 tx size with ALT = {size} bytes");
    assert!(size <= 1232, "airdrop batch tx {size} B > 1232");

    let heart = pda(&[b"heart", mint.as_ref()], &t.pid);
    // the launch spends part of the reserve (heart state, pump buy accounts); the crank tops up the shortfall first (as on prod)
    let need = t.svm.minimum_balance_for_rent_exemption(0) + 20 * t.svm.minimum_balance_for_rent_exemption(170);
    let have = t.svm.get_balance(&escrow).unwrap();
    println!("escrow before airdrop {have}, needs {need} for 20 ATAs");
    if have < need { t.svm.airdrop(&escrow, need - have).unwrap(); }
    let heart0 = t.svm.get_balance(&heart).unwrap();
    let cu1 = run(&mut t, &rs, &holds, 0, 10).expect("batch 1: recipients 0..10");
    assert_eq!(t.svm.get_account(&pda(&[b"rebirth", &0u64.to_le_bytes()], &t.pid)).unwrap().data[4], 2, "still Launched between batches");
    err(run(&mut t, &rs, &holds, 0, 10), "Custom(6007)"); // batch 1 again → nobody is paid twice
    assert_eq!(t.svm.get_balance(&heart).unwrap(), heart0, "reserve stays in escrow until the last batch");
    println!("between batches: escrow {} lamports, escrow tokens {}, total {total}", t.svm.get_balance(&escrow).unwrap(), tokens_of(&t, &ata_of(&escrow, &mint)));
    let cu2 = run(&mut t, &rs, &holds, 10, 10).expect("batch 2: recipients 10..20");
    println!("airdrop(20) in 2 batches: CU = {cu1} + {cu2}");
    assert!(cu1 < 1_400_000 && cu2 < 1_400_000);
    let got: Vec<u64> = rs.iter().map(|(o, _)| u64::from_le_bytes(t.svm.get_account(&ata_of(o, &mint)).unwrap().data[64..72].try_into().unwrap())).collect();
    assert_eq!(got.iter().sum::<u64>(), total, "all tokens distributed");
    for i in 0..19 { assert_eq!(got[i], (total as u128 * rs[i].1 as u128 / 10_000) as u64, "pro rata #{i}"); }
    assert_eq!(t.svm.get_balance(&escrow).unwrap_or(0), 0, "escrow reserve covered 20 ATAs and was emptied");
    assert!(t.svm.get_balance(&heart).unwrap() > heart0, "unused reserve went to the heart");
    assert_eq!(t.svm.get_account(&pda(&[b"rebirth", &0u64.to_le_bytes()], &t.pid)).unwrap().data[4], 5, "stage Done");
    err(run(&mut t, &rs, &holds, 10, 10), "Custom(6013)"); // replay
}

/// the single-tx airdrop of the old layout (no `start` byte) still works for 10 recipients — the most one tx can carry:
/// each recipient costs 6 instruction-trace entries (ATA create + 3 inner + system + transfer), the trace limit is 64.
#[test]
fn airdrop_10_recipients_single_tx_legacy_layout() {
    let mut t = setup();
    let original = Address::new_unique();
    let rs: Vec<(Address, u16)> = (0..10).map(|_| (Address::new_unique(), 1_000)).collect();
    launched(&mut t, &rs, original);
    let holds: Vec<Address> = rs.iter().map(|(o, _)| holding(&mut t.svm, &original, o, 1)).collect();
    let crank = t.crank.insecure_clone();
    let cu = { let ix = airdrop_ix(&t, &rs, &holds); send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank]) }.expect("10 in one tx");
    println!("airdrop(10) single tx CU = {cu}");
    assert_eq!(t.svm.get_account(&pda(&[b"rebirth", &0u64.to_le_bytes()], &t.pid)).unwrap().data[4], 5, "stage Done");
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

// ---------------- heart_tick modes 5/6: curve quoted in the buyback token (feature QUOTE_ASSETS) ----------------
struct Q { f: serde_json::Value, mint: Address, heart: Address, hata: Address, qata: Address, curve: Address }
fn qseg(q: &Q, name: &str, signers: &[Address]) -> Vec<AccountMeta> {
    q.f["ixs"][name]["keys"].as_array().unwrap().iter().map(|k| {
        let p = a(k["pubkey"].as_str().unwrap());
        AccountMeta { pubkey: p, is_signer: k["signer"].as_bool().unwrap() && signers.contains(&p), is_writable: k["writable"].as_bool().unwrap() }
    }).collect()
}
fn qix(q: &Q, name: &str, signers: &[Address]) -> Instruction {
    Instruction::new_with_bytes(a(q.f["ixs"][name]["program"].as_str().unwrap()), &hex::decode(q.f["ixs"][name]["data"].as_str().unwrap()).unwrap(), qseg(q, name, signers))
}
fn set_tokens(t: &mut T, ata: &Address, amount: u64) {
    let mut acc = t.svm.get_account(ata).unwrap();
    acc.data[64..72].copy_from_slice(&amount.to_le_bytes());
    t.svm.set_account(*ata, acc).unwrap();
}
fn ata_create(payer: &Address, owner: &Address, mint: &Address) -> Instruction {
    Instruction::new_with_bytes(ATA, &[1], vec![AccountMeta::new(*payer, true), AccountMeta::new(ata_of(owner, mint), false),
        AccountMeta::new_readonly(*owner, false), AccountMeta::new_readonly(*mint, false), AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(T22, false)])
}
fn tokens_of(t: &T, ata: &Address) -> u64 { t.svm.get_account(ata).map(|x| u64::from_le_bytes(x.data[64..72].try_into().unwrap())).unwrap_or(0) }

/// launched "DEFIB" (defib-test-mint-0) + set_defib_mint + a pump coin QC quoted in it, fee shares locked to our heart/burn, heart initialized.
fn quote_setup() -> (T, Q) {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique());
    let op = t.op.insecure_clone();
    let ix = Instruction::new_with_bytes(t.pid, &[&[2u8][..], t.mint.pubkey().as_ref()].concat(), vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let f: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/quote.json")).unwrap()).unwrap();
    for (k, v) in f["accounts"].as_object().unwrap() {
        if t.svm.get_account(&a(k)).is_some() { continue; } // keep launch.json's snapshot of shared pump state
        let data = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap();
        t.svm.set_account(a(k), Account { lamports: v["lamports"].as_u64().unwrap(), data, owner: a(v["owner"].as_str().unwrap()), executable: false, rent_epoch: 0 }).unwrap();
    }
    assert_eq!(a(f["quote"].as_str().unwrap()), t.mint.pubkey());
    let q = Q { mint: a(f["mint"].as_str().unwrap()), heart: a(f["heart"].as_str().unwrap()), hata: a(f["heartAta"].as_str().unwrap()),
        qata: a(f["heartQuoteAta"].as_str().unwrap()), curve: a(f["curve"].as_str().unwrap()), f };
    assert_eq!(q.heart, pda(&[b"heart", q.mint.as_ref()], &t.pid));
    let (qk, ck) = (kp(q.f["mintSecret"].as_str().unwrap()), kp(q.f["creatorSecret"].as_str().unwrap()));
    t.svm.airdrop(&ck.pubkey(), 5 * SOL).unwrap();
    let s = [qk.pubkey(), ck.pubkey()];
    send(&mut t.svm, &[solana_compute_budget(1_400_000), qix(&q, "create", &s)], &[&ck, &qk]).expect("create_v2 quoted in DEFIB");
    // the curve really is quoted in the buyback token
    assert_eq!(&t.svm.get_account(&q.curve).unwrap().data[83..115], t.mint.pubkey().as_ref());
    // pump distributes the quote-token fees to each current shareholder's quote ATA during the update → it must exist
    // …and so must the creator vault's quote ATA (owner = pump creator-vault PDA of the sharing config)
    let cata = ata_create(&ck.pubkey(), &ck.pubkey(), &t.mint.pubkey());
    let cv = a(q.f["ixs"]["updateShares"]["keys"][7]["pubkey"].as_str().unwrap());
    let vata = ata_create(&ck.pubkey(), &cv, &t.mint.pubkey());
    send(&mut t.svm, &[solana_compute_budget(1_400_000), cata, vata, qix(&q, "createSharing", &s), qix(&q, "updateShares", &s)], &[&ck]).expect("lock shares");
    let crank = t.crank.insecure_clone();
    let ix = Instruction::new_with_bytes(t.pid, &[10], vec![
        AccountMeta::new(crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new_readonly(q.mint, false), AccountMeta::new_readonly(a(q.f["sharing"].as_str().unwrap()), false),
        AccountMeta::new(q.heart, false), AccountMeta::new(pda(&[b"heart_state", q.mint.as_ref()], &t.pid), false),
        AccountMeta::new_readonly(SYSTEM, false)]);
    send(&mut t.svm, &[ix], &[&crank]).expect("init_heart for a quote-pair coin");
    // heart capital in the buyback token (as its 80% fee share would deliver) + SOL for the accounts pump creates
    send(&mut t.svm, &[qix(&q, "heartQuoteAta", &s)], &[&ck]).unwrap();
    set_tokens(&mut t, &q.qata, 1_000_000_000_000);
    t.svm.airdrop(&q.heart, SOL / 20).unwrap();
    (t, q)
}
fn qtick_ix(t: &T, q: &Q, mode: u8, tweak: impl Fn(&mut Vec<AccountMeta>)) -> Instruction {
    let mut m = vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(pda(&[b"heart_state", q.mint.as_ref()], &t.pid), false), AccountMeta::new(q.heart, false),
        AccountMeta::new(q.mint, false), AccountMeta::new(q.hata, false), AccountMeta::new(q.curve, false),
        AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(T22, false)];
    let n = if mode == 5 {
        m.extend(qseg(q, "heartAta", &[])); let b = qseg(q, "heartBuy", &[]); let n = b.len(); m.extend(b); m.push(AccountMeta::new_readonly(ATA, false)); n
    } else { let s = qseg(q, "heartSell", &[]); let n = s.len(); m.extend(s); n };
    tweak(&mut m);
    Instruction::new_with_bytes(t.pid, &[8, mode, n as u8], m)
}
fn qtick(t: &mut T, ix: Instruction) -> Result<String, String> {
    let crank = t.crank.insecure_clone();
    let tx = Transaction::new(&[&crank], Message::new(&[solana_compute_budget(1_400_000), ix], Some(&crank.pubkey())), t.svm.latest_blockhash());
    let r = t.svm.send_transaction(tx).map(|m| m.logs.iter().find(|l| l.contains("heart:")).cloned().unwrap_or_default())
        .map_err(|f| format!("{:?}\n{}", f.err, f.meta.logs.join("\n")));
    t.svm.expire_blockhash();
    r
}

#[test]
fn heart_quote_modes_trade_in_buyback_token_only_when_enabled() {
    let (mut t, q) = quote_setup();
    let op = t.op.insecure_clone();
    // flag off → refused, nothing moves
    let ix = qtick_ix(&t, &q, 5, |_| {});
    assert!(qtick(&mut t, ix).unwrap_err().contains("Custom(6013)"), "feature off");
    let ix = features_ix(&t, &op.pubkey(), 1);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    // first tick only observes (sets the reference price)
    let ix = qtick_ix(&t, &q, 5, |_| {});
    assert_eq!(qtick(&mut t, ix).unwrap(), "");
    // silence → QUIET buy paid in the buyback token
    warp(&mut t, 10, 100);
    let q0 = tokens_of(&t, &q.qata);
    let sol0 = t.svm.get_account(&q.heart).unwrap().lamports;
    let ix = qtick_ix(&t, &q, 5, |_| {});
    let log = qtick(&mut t, ix).unwrap();
    assert!(log.contains("heart:QUIET:"), "{log}");
    let spent = q0 - tokens_of(&t, &q.qata);
    assert_eq!(spent, 15_000_000_000, "1.5% of the quote balance");
    let bought = tokens_of(&t, &q.hata);
    assert!(bought > 0);
    let sol1 = t.svm.get_account(&q.heart).unwrap().lamports;
    assert!(sol0 - sol1 < SOL / 100, "SOL only for account rent, not for the trade: {}", sol0 - sol1);
    // quote balance now below the token side → QUIET sell back into the buyback token
    set_tokens(&mut t, &q.qata, 10_000_000_000);
    warp(&mut t, 10, 100);
    let ix = qtick_ix(&t, &q, 5, |_| {});
    assert!(qtick(&mut t, ix).unwrap_err().contains("Custom(6014)"), "decision needs the sell segment");
    let ix = qtick_ix(&t, &q, 6, |_| {});
    let log = qtick(&mut t, ix).unwrap();
    assert!(log.contains("heart:QUIET:"), "{log}");
    assert!(tokens_of(&t, &q.hata) < bought);
    assert!(tokens_of(&t, &q.qata) > 10_000_000_000);
}

#[test]
fn heart_quote_modes_reject_foreign_accounts() {
    let (mut t, q) = quote_setup();
    let op = t.op.insecure_clone();
    let ix = features_ix(&t, &op.pubkey(), 1);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let ix = qtick_ix(&t, &q, 5, |_| {});
    qtick(&mut t, ix).unwrap();
    warp(&mut t, 10, 100);
    let att = Address::new_unique();
    let fake_prog = Address::new_unique();
    let base = N_FIXED_T + 6; // start of the pump buy segment in mode 5
    let cases: Vec<(&str, Box<dyn Fn(&mut Vec<AccountMeta>)>, &str)> = vec![
        ("attacker's quote ATA as capital", Box::new(move |m: &mut Vec<AccountMeta>| m[base + 15].pubkey = att), "Custom(6005)"),
        ("attacker as user", Box::new(move |m: &mut Vec<AccountMeta>| m[base + 13].pubkey = att), "Custom(6005)"),
        ("other quote mint", Box::new(move |m: &mut Vec<AccountMeta>| m[base + 2].pubkey = att), "Custom(6005)"),
        ("fake pump program", Box::new(move |m: &mut Vec<AccountMeta>| m[base + 26].pubkey = fake_prog), "Custom(6005)"),
        ("foreign curve", Box::new(move |m: &mut Vec<AccountMeta>| m[6].pubkey = att), "Custom(6005)"),
    ];
    for (what, tw, code) in cases {
        let ix = qtick_ix(&t, &q, 5, |m| tw(m));
        let e = qtick(&mut t, ix).unwrap_err();
        assert!(e.contains(code), "{what}: {e}");
    }
    // a SOL-quoted coin (the launched one) can't be driven through the quote modes
    let ix = qtick_ix(&t, &q, 5, |m| {
        let mint = t.mint.pubkey(); let heart = pda(&[b"heart", mint.as_ref()], &t.pid);
        m[2].pubkey = pda(&[b"heart_state", mint.as_ref()], &t.pid); m[3].pubkey = heart; m[4].pubkey = mint;
        m[5].pubkey = ata_of(&heart, &mint); m[6].pubkey = a(t.f["ixs"]["createV2"]["keys"][2]["pubkey"].as_str().unwrap());
    });
    assert!(qtick(&mut t, ix).unwrap_err().contains("Custom(6007)"), "SOL curve in quote mode");
    // paused → refused
    let mut d = vec![3u8, 1];
    let ix = Instruction::new_with_bytes(t.pid, &d, vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    d.clear();
    let ix = qtick_ix(&t, &q, 5, |_| {});
    assert!(qtick(&mut t, ix).unwrap_err().contains("Custom(6004)"));
    // nothing left the heart's quote balance in any refused attempt
    assert_eq!(tokens_of(&t, &q.qata), 1_000_000_000_000);
}
const N_FIXED_T: usize = 9;

// ---------------- rebirth quoted in the buyback token (feature QUOTE_LAUNCH) ----------------
struct PairT { f: serde_json::Value, mint: Keypair, escrow: Address, rebirth: Address, heart: Address, eqata: Address, hqata: Address,
    original: Address, list: Vec<(Address, u16)> }
fn pseg(p: &PairT, name: &str) -> Vec<AccountMeta> {
    let m = p.mint.pubkey();
    p.f["ixs"][name]["keys"].as_array().unwrap().iter().map(|k| {
        let pk = a(k["pubkey"].as_str().unwrap());
        AccountMeta { pubkey: pk, is_signer: k["signer"].as_bool().unwrap() && pk == m, is_writable: k["writable"].as_bool().unwrap() }
    }).collect()
}
fn ata_seg(payer: &Address, owner: &Address, mint: &Address) -> Vec<AccountMeta> {
    vec![AccountMeta::new(*payer, false), AccountMeta::new(ata_of(owner, mint), false), AccountMeta::new_readonly(*owner, false),
        AccountMeta::new_readonly(*mint, false), AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(T22, false)]
}
/// Rebirth #0 (= the buyback token) launched, defib mint set, features on, Rebirth #1 begun with `charge` SOL.
fn pair_setup(features: u64, charge: u64) -> (T, PairT) {
    let mut t = setup();
    launched(&mut t, &[(Address::new_unique(), 10_000)], Address::new_unique());
    let op = t.op.insecure_clone();
    let ix = Instruction::new_with_bytes(t.pid, &[&[2u8][..], t.mint.pubkey().as_ref()].concat(), vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let ix = features_ix(&t, &op.pubkey(), features);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let f: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pair.json")).unwrap()).unwrap();
    for (k, v) in f["accounts"].as_object().unwrap() {
        if t.svm.get_account(&a(k)).is_some() { continue; }
        let data = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap();
        t.svm.set_account(a(k), Account { lamports: v["lamports"].as_u64().unwrap(), data, owner: a(v["owner"].as_str().unwrap()), executable: false, rent_epoch: 0 }).unwrap();
    }
    // Rebirth #1
    let n1 = 1u64.to_le_bytes();
    let charge_pda = pda(&[b"charge"], &t.pid);
    let rent0 = t.svm.minimum_balance_for_rent_exemption(0);
    t.svm.set_account(charge_pda, Account { lamports: rent0 + charge, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let (original, list) = (Address::new_unique(), vec![(Address::new_unique(), 6_000u16), (Address::new_unique(), 4_000u16)]);
    let root: [u8; 32] = Sha256::digest(list_bytes(&list)).into();
    let mut d = vec![5u8];
    d.extend(original.as_ref()); d.extend([7u8; 32]); d.extend(root);
    for s in [&b"GATO Reborn"[..], &b"GATOREBORN"[..], &b"https://usedefib.com/meta/0.json"[..]] { d.push(s.len() as u8); d.extend(s); }
    let (rebirth, escrow) = (pda(&[b"rebirth", &n1], &t.pid), pda(&[b"escrow", &n1], &t.pid));
    let ix = Instruction::new_with_bytes(t.pid, &d, vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(t.sel.pubkey(), true),
        AccountMeta::new(pda(&[b"config"], &t.pid), false), AccountMeta::new(charge_pda, false),
        AccountMeta::new(rebirth, false), AccountMeta::new(escrow, false), AccountMeta::new_readonly(SYSTEM, false)]);
    let (crank, sel) = (t.crank.insecure_clone(), t.sel.insecure_clone());
    send(&mut t.svm, &[ix], &[&crank, &sel]).unwrap();
    let mint = kp(f["mintSecret"].as_str().unwrap());
    assert_eq!(a(f["escrow"].as_str().unwrap()), escrow);
    let heart = pda(&[b"heart", mint.pubkey().as_ref()], &t.pid);
    let p = PairT { escrow, rebirth, heart, eqata: ata_of(&escrow, &t.mint.pubkey()), hqata: ata_of(&heart, &t.mint.pubkey()), mint, f, original, list };
    (t, p)
}
fn quote_buy_ix(t: &T, p: &PairT) -> Instruction {
    let q = t.mint.pubkey();
    let mut m = vec![AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(p.rebirth, false), AccountMeta::new(p.escrow, false), AccountMeta::new(q, false), AccountMeta::new(p.eqata, false),
        AccountMeta::new(a(t.f["ixs"]["createV2"]["keys"][2]["pubkey"].as_str().unwrap()), false),
        AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(T22, false)];
    m.extend(pseg(p, "escrowQuoteAta")); m.extend(pseg(p, "escrowQuoteBuy")); m.push(AccountMeta::new_readonly(ATA, false));
    Instruction::new_with_bytes(t.pid, &[12, 1], m)
}
fn launch_quoted_ix(t: &T, p: &PairT, tweak: impl Fn(&mut Vec<AccountMeta>)) -> Instruction {
    let (q, mint) = (t.mint.pubkey(), p.mint.pubkey());
    let burn = pda(&[b"burn"], &t.pid);
    let mut m = vec![AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(p.rebirth, false), AccountMeta::new(p.escrow, false), AccountMeta::new(mint, true),
        AccountMeta::new(p.heart, false), AccountMeta::new(pda(&[b"heart_state", mint.as_ref()], &t.pid), false),
        AccountMeta::new_readonly(burn, false), AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(q, false),
        AccountMeta::new(p.eqata, false), AccountMeta::new(p.hqata, false), AccountMeta::new_readonly(T22, false), AccountMeta::new_readonly(ATA, false)];
    let create = pseg(p, "create"); let n_create = create.len();
    m.extend(create);
    m.extend(ata_seg(&p.escrow, &p.escrow, &mint));
    for s in ["createSharing", "updateShares", "buy"] { m.extend(pseg(p, s)); }
    tweak(&mut m);
    let mut d = vec![13u8]; d.extend(1u64.to_le_bytes()); d.push(n_create as u8);
    Instruction::new_with_bytes(t.pid, &d, m)
}
fn send_cb(t: &mut T, ix: Instruction, extra: Option<&Keypair>) -> Result<u64, String> {
    let crank = t.crank.insecure_clone();
    let mut s: Vec<&Keypair> = vec![&crank]; if let Some(k) = extra { s.push(k); }
    send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &s)
}
/// what the crank does before the quoted launch: buyback-token accounts that can exist before the coin (any payer)
fn precreate(t: &mut T, p: &PairT) {
    let c = t.crank.insecure_clone(); let q = t.mint.pubkey();
    let k = |i: usize| a(p.f["ixs"]["buy"]["keys"][i]["pubkey"].as_str().unwrap());
    let owners = [a(p.f["creatorVault"].as_str().unwrap()), p.heart, pda(&[b"burn"], &t.pid), k(6), k(8), k(20)];
    let ixs: Vec<Instruction> = owners.iter().map(|o| { let mut v = ata_seg(&c.pubkey(), o, &q); v[0].is_signer = true; Instruction::new_with_bytes(ATA, &[1], v) }).collect();
    send(&mut t.svm, &ixs, &[&c]).unwrap();
}
fn stage_of(t: &T, rebirth: &Address) -> u8 { t.svm.get_account(rebirth).unwrap().data[4] }

#[test]
fn pair_launch_buys_quote_then_launches_locked_and_funds_heart_in_quote() {
    let (mut t, p) = pair_setup(FEATURE_BITS_ALL, SOL / 2);
    let esc0 = t.svm.get_account(&p.escrow).unwrap().lamports;
    // launch before the quote buy → wrong stage
    let ix = launch_quoted_ix(&t, &p, |_| {});
    let mk = p.mint.insecure_clone();
    assert!(send_cb(&mut t, ix, Some(&mk)).unwrap_err().contains("Custom(6013)"));
    // step 1: escrow SOL → buyback token
    let ix = quote_buy_ix(&t, &p);
    send_cb(&mut t, ix, None).expect("quote buy");
    assert_eq!(stage_of(&t, &p.rebirth), 6);
    let held = tokens_of(&t, &p.eqata);
    assert!(held > 0);
    let esc1 = t.svm.get_account(&p.escrow).unwrap().lamports;
    assert!(esc0 - esc1 > SOL / 2 - SOL / 10, "most of the charge was swapped: {}", esc0 - esc1);
    // a second quote buy is refused (stage moved on)
    let ix = quote_buy_ix(&t, &p);
    assert!(send_cb(&mut t, ix, None).unwrap_err().contains("Custom(6013)"));
    // step 2: atomic quoted launch (helper token accounts pre-created by the crank)
    precreate(&mut t, &p);
    let ix = launch_quoted_ix(&t, &p, |_| {});
    let c = t.crank.insecure_clone();
    let tx = Transaction::new(&[&c, &mk], Message::new(&[solana_compute_budget(1_400_000), ix], Some(&c.pubkey())), t.svm.latest_blockhash());
    let meta = t.svm.send_transaction(tx).map_err(|f| format!("{:?}\n{}", f.err, f.meta.logs.join("\n"))).expect("quoted launch");
    t.svm.expire_blockhash();
    let trace = 2 + meta.inner_instructions.iter().map(|v| v.len()).sum::<usize>();
    println!("launch_quoted CU {} trace {trace}/64", meta.compute_units_consumed);
    assert!(trace <= 60, "keep headroom under the 64-invocation limit: {trace}");
    assert_eq!(stage_of(&t, &p.rebirth), 2);
    let mint = p.mint.pubkey();
    let curve = t.svm.get_account(&a(p.f["ixs"]["create"]["keys"][2]["pubkey"].as_str().unwrap())).unwrap();
    assert_eq!(&curve.data[83..115], t.mint.pubkey().as_ref(), "curve quoted in the buyback token");
    // fee shares locked 80/20 to heart/burn
    let sc = t.svm.get_account(&a(p.f["sharing"].as_str().unwrap())).unwrap();
    assert_eq!(sc.data[75], 1, "admin revoked");
    assert_eq!(&sc.data[80..112], p.heart.as_ref()); assert_eq!(u16::from_le_bytes([sc.data[112], sc.data[113]]), 8_000);
    assert_eq!(&sc.data[114..146], pda(&[b"burn"], &t.pid).as_ref()); assert_eq!(u16::from_le_bytes([sc.data[146], sc.data[147]]), 2_000);
    // split: first buy (airdrop tokens) / heart capital in the buyback token (heart_capital_bps = 50%)
    let airdrop_tokens = tokens_of(&t, &ata_of(&p.escrow, &mint));
    assert!(airdrop_tokens > 0);
    assert_eq!(tokens_of(&t, &p.eqata), 0, "escrow keeps no buyback tokens");
    let cap = tokens_of(&t, &p.hqata);
    assert!(cap.abs_diff(held / 2) <= 1, "heart capital {cap} vs held {held}");
    let hs = t.svm.get_account(&pda(&[b"heart_state", mint.as_ref()], &t.pid)).unwrap();
    assert_eq!(hs.data[0], 0xD3);
    assert_eq!(u64::from_le_bytes(hs.data[35..43].try_into().unwrap()), cap);
    // escrow keeps exactly the airdrop reserve; the rest of the SOL went to the heart
    let rent = |n: usize| t.svm.minimum_balance_for_rent_exemption(n);
    assert_eq!(t.svm.get_account(&p.escrow).unwrap().lamports, rent(0) + 20 * rent(170));
    let hv = t.svm.get_account(&p.heart).unwrap().lamports;
    println!("heart SOL after quoted launch {hv}, escrow spent on launch {}", esc1 - rent(0) - 20 * rent(170) - (hv - rent(0)));
    assert!(hv > rent(0));
    // burn vault's buyback-token account exists for its 20% share
    assert!(t.svm.get_account(&ata_of(&pda(&[b"burn"], &t.pid), &t.mint.pubkey())).is_some());
    // the airdrop follows exactly as for SOL launches (same instruction, Rebirth #1)
    let holds: Vec<Address> = p.list.iter().map(|(o, _)| holding(&mut t.svm, &p.original, o, 1_000)).collect();
    let mut metas = vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(p.rebirth, false), AccountMeta::new(p.escrow, false), AccountMeta::new_readonly(mint, false),
        AccountMeta::new(ata_of(&p.escrow, &mint), false), AccountMeta::new(p.heart, false), AccountMeta::new_readonly(T22, false),
        AccountMeta::new_readonly(ATA, false), AccountMeta::new_readonly(SYSTEM, false)];
    for ((o, _), h) in p.list.iter().zip(&holds) {
        metas.push(AccountMeta::new_readonly(*o, false)); metas.push(AccountMeta::new(ata_of(o, &mint), false)); metas.push(AccountMeta::new_readonly(*h, false));
    }
    let mut d = vec![7u8]; d.extend(list_bytes(&p.list));
    let ix = Instruction::new_with_bytes(t.pid, &d, metas);
    send_cb(&mut t, ix, None).expect("airdrop after quoted launch");
    let got: Vec<u64> = p.list.iter().map(|(o, _)| tokens_of(&t, &ata_of(o, &mint))).collect();
    assert_eq!(got.iter().sum::<u64>(), airdrop_tokens);
    assert_eq!(got[0], airdrop_tokens * 6 / 10);
    assert_eq!(t.svm.get_balance(&p.escrow).unwrap_or(0), 0, "escrow emptied");
    assert_eq!(stage_of(&t, &p.rebirth), 5);
}

#[test]
fn pair_launch_gated_and_rejects_foreign_accounts() {
    // flag off → both steps refused
    let (mut t, p) = pair_setup(1, SOL / 2);
    let ix = quote_buy_ix(&t, &p);
    assert!(send_cb(&mut t, ix, None).unwrap_err().contains("Custom(6013)"), "QUOTE_LAUNCH off");
    // flag on → SOL launch for the same rebirth refused (no racing into the other path)
    let op = t.op.insecure_clone();
    let ix = features_ix(&t, &op.pubkey(), FEATURE_BITS_ALL);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let ix = quote_buy_ix(&t, &p);
    send_cb(&mut t, ix, None).unwrap();
    precreate(&mut t, &p);
    let esc = t.svm.get_account(&p.escrow).unwrap().lamports;
    let held = tokens_of(&t, &p.eqata);
    let mk = p.mint.insecure_clone();
    let att = Address::new_unique();
    let q = t.mint.pubkey();
    let mint = p.mint.pubkey();
    // offsets
    let nf = 14; let n_create = p.f["ixs"]["create"]["keys"].as_array().unwrap().len();
    let atas = nf + n_create; let shares = atas + 6 + 13; let buy = shares + 21;
    let cases: Vec<(&str, Box<dyn Fn(&mut Vec<AccountMeta>)>, &str)> = vec![
        ("escrow pays an attacker's account", Box::new(move |m: &mut Vec<AccountMeta>| { m[atas + 2].pubkey = att; m[atas + 1].pubkey = ata_of(&att, &mint); }), "Custom(6005)"),
        ("attacker as buyer", Box::new(move |m: &mut Vec<AccountMeta>| m[buy + 13].pubkey = att), "Custom(6005)"),
        ("another quote mint in create", Box::new(move |m: &mut Vec<AccountMeta>| m[nf + 16].pubkey = att), "Custom(6005)"),
        ("fake pump program", Box::new(move |m: &mut Vec<AccountMeta>| m[nf + 15].pubkey = att), "Custom(6005)"),
        ("attacker authority in shares", Box::new(move |m: &mut Vec<AccountMeta>| m[shares + 2].pubkey = att), "Custom(6005)"),
        ("heart capital to attacker's token account", Box::new(move |m: &mut Vec<AccountMeta>| m[11].pubkey = ata_of(&att, &q)), "Custom(6005)"),
        ("other buyback mint", Box::new(move |m: &mut Vec<AccountMeta>| m[9].pubkey = att), "Custom(6007)"),
    ];
    for (what, tw, code) in cases {
        let ix = launch_quoted_ix(&t, &p, |m| tw(m));
        let e = send_cb(&mut t, ix, Some(&mk)).unwrap_err();
        assert!(e.contains(code), "{what}: {e}");
    }
    // pause → refused
    let ix = Instruction::new_with_bytes(t.pid, &[3u8, 1], vec![AccountMeta::new_readonly(op.pubkey(), true), AccountMeta::new(pda(&[b"config"], &t.pid), false)]);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let ix = launch_quoted_ix(&t, &p, |_| {});
    assert!(send_cb(&mut t, ix, Some(&mk)).unwrap_err().contains("Custom(6004)"));
    // nothing moved in any refused attempt
    assert_eq!(t.svm.get_account(&p.escrow).unwrap().lamports, esc);
    assert_eq!(tokens_of(&t, &p.eqata), held);
    assert_eq!(stage_of(&t, &p.rebirth), 6);
}

#[test]
fn sol_launch_refused_while_quote_launch_on() {
    let mut t = setup();
    begin(&mut t, SOL / 2);
    let op = t.op.insecure_clone();
    let ix = features_ix(&t, &op.pubkey(), 2);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let (crank, mint) = (t.crank.insecure_clone(), t.mint.insecure_clone());
    let ix = launch_ix(&t, |_| {});
    assert!(send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank, &mint]).unwrap_err().contains("Custom(6013)"));
    let ix = features_ix(&t, &op.pubkey(), 0);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let ix = launch_ix(&t, |_| {});
    send(&mut t.svm, &[solana_compute_budget(1_400_000), ix], &[&crank, &mint]).unwrap();
}
const FEATURE_BITS_ALL: u64 = 3;

// ---------------- heart_tick modes 7/8: a curve quoted in the buyback token, migrated (migrate_v2) to its coin/quote pool ----------------
fn load_accounts(t: &mut T, f: &serde_json::Value) {
    for (k, v) in f["accounts"].as_object().unwrap() {
        if t.svm.get_account(&a(k)).is_some() { continue; }
        let data = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap();
        t.svm.set_account(a(k), Account { lamports: v["lamports"].as_u64().unwrap(), data, owner: a(v["owner"].as_str().unwrap()), executable: false, rent_epoch: 0 }).unwrap();
    }
}
fn fx_ix(v: &serde_json::Value, signers: &[Address]) -> Instruction {
    let keys = v["keys"].as_array().unwrap().iter().map(|k| {
        let p = a(k["pubkey"].as_str().unwrap());
        AccountMeta { pubkey: p, is_signer: k["signer"].as_bool().unwrap() && signers.contains(&p), is_writable: k["writable"].as_bool().unwrap() }
    }).collect();
    Instruction::new_with_bytes(a(v["program"].as_str().unwrap()), &hex::decode(v["data"].as_str().unwrap()).unwrap(), keys)
}
const PUMP_AMM_ID: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";

/// quote_setup + QUOTE_ASSETS on, then a trader buys QC's whole curve with the buyback token and migrate_v2 creates the
/// canonical QC/buyback-token PumpSwap pool (real pump + pump_amm programs). Returns the qamm fixture and the pool.
fn qamm_setup() -> (T, Q, serde_json::Value, Address) {
    let (mut t, q) = quote_setup();
    let op = t.op.insecure_clone();
    let ix = features_ix(&t, &op.pubkey(), 1);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let f: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/qamm.json")).unwrap()).unwrap();
    load_accounts(&mut t, &f);
    let tr = Keypair::new_from_array(*crate_seed(b"defib-test-trader"));
    t.svm.airdrop(&tr.pubkey(), 50 * SOL).unwrap();
    let qmint = t.mint.pubkey();
    let tq = ata_of(&tr.pubkey(), &qmint);
    assert_eq!(qseg(&q, "traderBuy", &[])[15].pubkey, tq, "trader quote ATA");
    send(&mut t.svm, &[ata_create(&tr.pubkey(), &tr.pubkey(), &qmint), qix(&q, "traderAta", &[tr.pubkey()])], &[&tr]).unwrap();
    // credit the trader with buyback tokens to pay for the whole curve
    set_tokens(&mut t, &tq, u64::MAX / 4);
    // buy the whole remaining curve → complete
    let real_tok = u64::from_le_bytes(t.svm.get_account(&q.curve).unwrap().data[24..32].try_into().unwrap());
    let mut buy = qix(&q, "traderBuy", &[tr.pubkey()]);
    buy.data[8..16].copy_from_slice(&real_tok.to_le_bytes());
    buy.data[16..24].copy_from_slice(&(u64::MAX / 8).to_le_bytes());
    send(&mut t.svm, &[solana_compute_budget(1_400_000), buy], &[&tr]).expect("trader completes the quoted curve");
    assert_eq!(t.svm.get_account(&q.curve).unwrap().data[48], 1, "curve complete");
    // before migration: the heart can't trade (curve complete, no pool yet)
    let ix = qtick_ix(&t, &q, 5, |_| {});
    assert!(qtick(&mut t, ix).unwrap_err().contains("Custom(6013)"), "complete curve refused in modes 5/6");
    // migrate_v2 (permissionless) → canonical pool ["pool", 0, pool_authority(QC), QC, DEFIB]
    let mig = fx_ix(&f["migrate"], &[tr.pubkey()]);
    send(&mut t.svm, &[solana_compute_budget(1_400_000), mig], &[&tr]).expect("migrate_v2 to the quoted pool");
    let pool = a(f["pool"].as_str().unwrap());
    let pd = t.svm.get_account(&pool).expect("pool exists");
    assert_eq!(pd.owner, a(PUMP_AMM_ID));
    assert_eq!(&pd.data[43..75], q.mint.as_ref(), "base = QC");
    assert_eq!(&pd.data[75..107], qmint.as_ref(), "quote = the buyback token");
    (t, q, f, pool)
}
fn crate_seed(s: &[u8]) -> Box<[u8; 32]> {
    use sha2::Digest;
    Box::new(sha2::Sha256::digest(s).into())
}
/// heart_tick for modes 7 (buy: base ATA create + amm buy + ATA program) and 8 (sell: amm sell).
fn qamm_tick_ix(t: &T, q: &Q, f: &serde_json::Value, pool: Address, mode: u8, tweak: impl Fn(&mut Vec<AccountMeta>)) -> Instruction {
    let mut m = vec![
        AccountMeta::new(t.crank.pubkey(), true), AccountMeta::new_readonly(pda(&[b"config"], &t.pid), false),
        AccountMeta::new(pda(&[b"heart_state", q.mint.as_ref()], &t.pid), false), AccountMeta::new(q.heart, false),
        AccountMeta::new(q.mint, false), AccountMeta::new(q.hata, false), AccountMeta::new_readonly(pool, false),
        AccountMeta::new_readonly(SYSTEM, false), AccountMeta::new_readonly(T22, false)];
    let list = f[if mode == 7 { "heartBuy" } else { "heartSell" }].as_array().unwrap();
    let amm = list.iter().find(|ix| ix["program"] == PUMP_AMM_ID && ix["keys"].as_array().unwrap().len() >= 17).expect("amm swap ix");
    let seg = fx_ix(amm, &[]).accounts;
    let n = seg.len();
    if mode == 7 { m.extend(ata_seg(&q.heart, &q.heart, &q.mint)); }
    m.extend(seg);
    if mode == 7 { m.push(AccountMeta::new_readonly(ATA, false)); }
    tweak(&mut m);
    Instruction::new_with_bytes(t.pid, &[8, mode, n as u8], m)
}

/// Writes the post-migration accounts the SDK needs to build the heart's amm segments (step 2 of gen-qamm-fixtures.mjs).
#[test]
#[ignore]
fn dump_migrated_quoted_pool() {
    let (t, q, f, pool) = qamm_setup();
    let pd = t.svm.get_account(&pool).unwrap();
    let mut keys: Vec<Address> = f["migrate"]["keys"].as_array().unwrap().iter().map(|k| a(k["pubkey"].as_str().unwrap())).collect();
    keys.extend([pool, a(&bs58(&pd.data[139..171])), a(&bs58(&pd.data[171..203])), q.mint, t.mint.pubkey(), q.hata, q.qata, q.heart]);
    let mut out = serde_json::Map::new();
    for k in keys {
        if let Some(acc) = t.svm.get_account(&k) {
            if acc.executable { continue; }
            out.insert(k.to_string(), serde_json::json!({ "lamports": acc.lamports, "owner": acc.owner.to_string(),
                "data": base64::engine::general_purpose::STANDARD.encode(&acc.data) }));
        }
    }
    std::fs::write("/tmp/qamm-state.json", serde_json::to_string(&serde_json::json!({ "accounts": out })).unwrap()).unwrap();
}
fn bs58(b: &[u8]) -> String { Address::try_from(b).unwrap().to_string() }

#[test]
fn heart_trades_on_quoted_pumpswap_pool_after_migrate_v2() {
    let (mut t, q, f, pool) = qamm_setup();
    // the SOL-pool modes can't be pointed at the quoted pool
    let ix = qamm_tick_ix(&t, &q, &f, pool, 7, |_| {});
    let mut sol_ix = ix.clone(); sol_ix.data[1] = 4;
    assert!(qtick(&mut t, sol_ix).is_err(), "mode 4 refuses a non-WSOL pool");
    // first tick observes only (sets ref from the pool price)
    assert_eq!(qtick(&mut t, ix).unwrap(), "");
    let hs = t.svm.get_account(&pda(&[b"heart_state", q.mint.as_ref()], &t.pid)).unwrap();
    assert!(u128::from_le_bytes(hs.data[43..59].try_into().unwrap()) > 0, "ref set from the pool price");
    // silence → QUIET buy paid from the heart's buyback-token balance, no SOL wrapping
    warp(&mut t, 10, 100);
    let q0 = tokens_of(&t, &q.qata);
    let b0 = tokens_of(&t, &q.hata);
    let sol0 = t.svm.get_account(&q.heart).unwrap().lamports;
    let ix = qamm_tick_ix(&t, &q, &f, pool, 7, |_| {});
    let log = qtick(&mut t, ix).unwrap();
    assert!(log.contains("heart:QUIET:"), "{log}");
    assert_eq!(q0 - tokens_of(&t, &q.qata), q0 * 150 / 10_000, "1.5% of the quote balance");
    let bought = tokens_of(&t, &q.hata) - b0;
    assert!(bought > 0, "heart got QC from the pool");
    let sol1 = t.svm.get_account(&q.heart).unwrap().lamports;
    assert!(sol0 - sol1 < SOL / 100, "SOL only for account rent: {}", sol0 - sol1);
    // quote side now below the token side → QUIET sell back into the buyback token; buy segment → mode mismatch
    set_tokens(&mut t, &q.qata, 10_000_000_000);
    warp(&mut t, 10, 100);
    let ix = qamm_tick_ix(&t, &q, &f, pool, 7, |_| {});
    assert!(qtick(&mut t, ix).unwrap_err().contains("Custom(6014)"), "decision needs the sell segment");
    let tk = tokens_of(&t, &q.hata);
    let ix = qamm_tick_ix(&t, &q, &f, pool, 8, |_| {});
    let log = qtick(&mut t, ix).unwrap();
    assert!(log.contains("heart:QUIET:"), "{log}");
    assert!(tokens_of(&t, &q.hata) < tk, "sold QC");
    assert!(tokens_of(&t, &q.qata) > 10_000_000_000, "received the buyback token");
}

#[test]
fn heart_quoted_amm_modes_reject_foreign_accounts_and_need_the_feature() {
    let (mut t, q, f, pool) = qamm_setup();
    let op = t.op.insecure_clone();
    let ix = qamm_tick_ix(&t, &q, &f, pool, 7, |_| {});
    qtick(&mut t, ix).unwrap();
    warp(&mut t, 10, 100);
    let att = Address::new_unique();
    let fake_prog = Address::new_unique();
    // a pump_amm-owned copy of the pool at a foreign address
    let fake_pool = Address::new_unique();
    let pacc = t.svm.get_account(&pool).unwrap();
    t.svm.set_account(fake_pool, pacc).unwrap();
    let amm = N_FIXED_T + 6; // start of the amm buy segment in mode 7
    let cases: Vec<(&str, Box<dyn Fn(&mut Vec<AccountMeta>)>, &str)> = vec![
        ("foreign pool", Box::new(move |m: &mut Vec<AccountMeta>| { m[6].pubkey = fake_pool; m[amm].pubkey = fake_pool; }), "Custom(6005)"),
        ("attacker's quote ATA as capital", Box::new(move |m: &mut Vec<AccountMeta>| m[amm + 6].pubkey = att), "Custom(6005)"),
        ("attacker as user", Box::new(move |m: &mut Vec<AccountMeta>| m[amm + 1].pubkey = att), "Custom(6005)"),
        ("other quote mint", Box::new(move |m: &mut Vec<AccountMeta>| m[amm + 4].pubkey = att), "Custom(6005)"),
        ("foreign base ATA", Box::new(move |m: &mut Vec<AccountMeta>| m[amm + 5].pubkey = att), "Custom(6005)"),
        ("fake pump_amm program", Box::new(move |m: &mut Vec<AccountMeta>| m[amm + 16].pubkey = fake_prog), "Custom(6005)"),
        ("fake quote token program", Box::new(move |m: &mut Vec<AccountMeta>| m[amm + 12].pubkey = fake_prog), "Custom(6012)"),
        ("other pool vault", Box::new(move |m: &mut Vec<AccountMeta>| m[amm + 8].pubkey = att), "Custom(6005)"),
    ];
    for (what, tw, code) in cases {
        let ix = qamm_tick_ix(&t, &q, &f, pool, 7, |m| tw(m));
        let e = qtick(&mut t, ix).unwrap_err();
        assert!(e.contains(code), "{what}: {e}");
    }
    // the crank's support probe: mode 7 with no accounts asks for more accounts (an old program says InvalidInstructionData)
    let probe = Instruction::new_with_bytes(t.pid, &[8, 7, 17], vec![AccountMeta::new(t.crank.pubkey(), true)]);
    assert!(qtick(&mut t, probe).unwrap_err().contains("NotEnoughAccountKeys"));
    // feature off → refused
    let ix = features_ix(&t, &op.pubkey(), 0);
    send(&mut t.svm, &[ix], &[&op]).unwrap();
    let ix = qamm_tick_ix(&t, &q, &f, pool, 7, |_| {});
    assert!(qtick(&mut t, ix).unwrap_err().contains("Custom(6013)"), "feature off");
    assert_eq!(tokens_of(&t, &q.qata), 1_000_000_000_000, "nothing left the heart's quote balance");
}
