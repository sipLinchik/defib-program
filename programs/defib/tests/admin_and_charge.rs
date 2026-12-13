//! LiteSVM integration tests on the SBPF v3 build (target/deploy/defib.so).
//! Focus: roles, bounds, one-time mint, and "nobody can take funds with someone else's key".
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_clock::Clock;
use solana_instruction::{AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_message::Message;
use solana_signer::Signer;
use solana_transaction::Transaction;

const SOL: u64 = 1_000_000_000;
const SO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/deploy/defib.so");
const LOADER: Address = Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");
const SYSTEM: Address = Address::from_str_const("11111111111111111111111111111111");

struct Env { svm: LiteSVM, pid: Address, auth: Keypair, operator: Keypair, selector: Keypair, attacker: Keypair }

fn pda(seeds: &[&[u8]], pid: &Address) -> Address { Address::find_program_address(seeds, pid).0 }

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

fn setup() -> Env {
    let mut svm = LiteSVM::new();
    let pid = Address::new_unique();
    svm.add_program_from_file(pid, SO).expect("load defib.so (run cargo-build-sbf first)");
    let auth = Keypair::new();
    // set upgrade authority in ProgramData: [u32 3][u64 slot][u8 Some][32 authority]
    let pd = Address::find_program_address(&[pid.as_ref()], &LOADER).0;
    let mut acc = svm.get_account(&pd).unwrap();
    acc.data[12] = 1;
    acc.data[13..45].copy_from_slice(auth.pubkey().as_ref());
    svm.set_account(pd, acc).unwrap();
    let (operator, selector, attacker) = (Keypair::new(), Keypair::new(), Keypair::new());
    for k in [&auth, &operator, &selector, &attacker] { svm.airdrop(&k.pubkey(), 10 * SOL).unwrap(); }
    Env { svm, pid, auth, operator, selector, attacker }
}

fn send(e: &mut Env, ix: Instruction, signer: &Keypair) -> Result<(), String> {
    let tx = Transaction::new(&[signer], Message::new(&[ix], Some(&signer.pubkey())), e.svm.latest_blockhash());
    let r = e.svm.send_transaction(tx).map(|_| ()).map_err(|f| format!("{:?} {}", f.err, f.meta.logs.join(" | ")));
    e.svm.expire_blockhash();
    r
}

fn init_ix(e: &Env, signer: &Address) -> Instruction {
    let mut data = vec![0u8];
    data.extend(e.operator.pubkey().as_ref()); data.extend(e.selector.pubkey().as_ref()); data.extend(params());
    Instruction::new_with_bytes(e.pid, &data, vec![
        AccountMeta::new(*signer, true),
        AccountMeta::new(pda(&[b"config"], &e.pid), false),
        AccountMeta::new(pda(&[b"charge"], &e.pid), false),
        AccountMeta::new(pda(&[b"burn"], &e.pid), false),
        AccountMeta::new_readonly(Address::find_program_address(&[e.pid.as_ref()], &LOADER).0, false),
        AccountMeta::new_readonly(SYSTEM, false),
    ])
}

fn op_ix(e: &Env, signer: &Address, tag: u8, data: &[u8]) -> Instruction {
    let mut d = vec![tag]; d.extend(data);
    Instruction::new_with_bytes(e.pid, &d, vec![AccountMeta::new_readonly(*signer, true), AccountMeta::new(pda(&[b"config"], &e.pid), false)])
}

fn sync_ix(e: &Env, charge: Address) -> Instruction {
    Instruction::new_with_bytes(e.pid, &[4], vec![AccountMeta::new(pda(&[b"config"], &e.pid), false), AccountMeta::new_readonly(charge, false)])
}

fn err_code(r: &Result<(), String>) -> String { r.as_ref().err().cloned().unwrap_or_default() }

fn initialized() -> Env {
    let mut e = setup();
    let ix = init_ix(&e, &e.auth.pubkey());
    let auth = e.auth.insecure_clone();
    send(&mut e, ix, &auth).expect("initialize");
    e
}

// config layout offsets (see state.rs): disc,ver | bump,cbump,bbump,paused,mint_set | operator | selector | mint | params | threshold, ema, accounted, last_sync, last_dis, discharges
const P_LEN: usize = 8 + 8 + 4 + 2 + 2 + 4 + 8 + 2 + 2 + 2 + 2 + 2 + 2 + 4 + 2 + 2 + 2 + 4 + 2;
const OFF_PAUSED: usize = 5;
const OFF_MINT_SET: usize = 6;
const OFF_MINT: usize = 7 + 64;
const OFF_STATE: usize = 7 + 96 + P_LEN;
fn cfg(e: &Env) -> Vec<u8> { e.svm.get_account(&pda(&[b"config"], &e.pid)).unwrap().data }
fn u64_at(d: &[u8], o: usize) -> u64 { u64::from_le_bytes(d[o..o + 8].try_into().unwrap()) }

#[test]
fn only_upgrade_authority_can_initialize() {
    let mut e = setup();
    let attacker = e.attacker.insecure_clone();
    let ix = init_ix(&e, &attacker.pubkey());
    let r = send(&mut e, ix, &attacker);
    assert!(err_code(&r).contains("Custom(6008)"), "{r:?}");
    let auth = e.auth.insecure_clone();
    let ix = init_ix(&e, &auth.pubkey());
    send(&mut e, ix, &auth).unwrap();
    // second initialize fails
    let ix = init_ix(&e, &auth.pubkey());
    assert!(send(&mut e, ix, &auth).is_err());
    let rent0 = e.svm.minimum_balance_for_rent_exemption(0);
    assert_eq!(e.svm.get_balance(&pda(&[b"charge"], &e.pid)), Some(rent0));
    assert_eq!(e.svm.get_balance(&pda(&[b"burn"], &e.pid)), Some(rent0));
}

#[test]
fn params_only_operator_and_only_within_bounds() {
    let mut e = initialized();
    let att = e.attacker.insecure_clone();
    let ix = op_ix(&e, &att.pubkey(), 1, &params());
    assert!(err_code(&send(&mut e, ix, &att)).contains("Custom(6000)"));
    let op = e.operator.insecure_clone();
    let mut bad = params();
    let n = bad.len(); bad[n - 6..n - 2].copy_from_slice(&50_000u32.to_le_bytes()); // crank comp > 10k lamports
    let ix = op_ix(&e, &op.pubkey(), 1, &bad);
    assert!(err_code(&send(&mut e, ix, &op)).contains("Custom(6002)"));
    let ix = op_ix(&e, &op.pubkey(), 1, &params());
    send(&mut e, ix, &op).unwrap();
    // selector key cannot act as operator
    let sel = e.selector.insecure_clone();
    let ix = op_ix(&e, &sel.pubkey(), 3, &[1]);
    assert!(err_code(&send(&mut e, ix, &sel)).contains("Custom(6000)"));
}

#[test]
fn defib_mint_set_exactly_once() {
    let mut e = initialized();
    let op = e.operator.insecure_clone();
    let att = e.attacker.insecure_clone();
    let mint = Address::new_unique();
    let ix = op_ix(&e, &att.pubkey(), 2, mint.as_ref());
    assert!(err_code(&send(&mut e, ix, &att)).contains("Custom(6000)"));
    let ix = op_ix(&e, &op.pubkey(), 2, mint.as_ref());
    send(&mut e, ix, &op).unwrap();
    let d = cfg(&e);
    assert_eq!(d[OFF_MINT_SET], 1);
    assert_eq!(&d[OFF_MINT..OFF_MINT + 32], mint.as_ref());
    let other = Address::new_unique();
    let ix = op_ix(&e, &op.pubkey(), 2, other.as_ref());
    assert!(err_code(&send(&mut e, ix, &op)).contains("Custom(6003)"));
    assert_eq!(&cfg(&e)[OFF_MINT..OFF_MINT + 32], mint.as_ref());
}

#[test]
fn pause_only_operator() {
    let mut e = initialized();
    let att = e.attacker.insecure_clone();
    let ix = op_ix(&e, &att.pubkey(), 3, &[1]);
    assert!(send(&mut e, ix, &att).is_err());
    let op = e.operator.insecure_clone();
    let ix = op_ix(&e, &op.pubkey(), 3, &[1]);
    send(&mut e, ix, &op).unwrap();
    assert_eq!(cfg(&e)[OFF_PAUSED], 1);
}

#[test]
fn sync_charge_accounts_inflow_and_rejects_fake_vault() {
    let mut e = initialized();
    let charge = pda(&[b"charge"], &e.pid);
    let rent0 = e.svm.minimum_balance_for_rent_exemption(0);
    // fees arrive (as pump distribute_creator_fees would do)
    e.svm.set_account(charge, Account { lamports: rent0 + SOL / 2, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let mut clock: Clock = e.svm.get_sysvar();
    clock.unix_timestamp += 300;
    e.svm.set_sysvar(&clock);
    let payer = e.attacker.insecure_clone(); // permissionless: anyone may sync
    let ix = sync_ix(&e, charge);
    send(&mut e, ix, &payer).unwrap();
    let d = cfg(&e);
    let (threshold, ema, accounted) = (u64_at(&d, OFF_STATE), u64_at(&d, OFF_STATE + 8), u64_at(&d, OFF_STATE + 16));
    assert_eq!(accounted, SOL / 2);
    assert!(ema > 0, "ema {ema}");
    assert_eq!(threshold, SOL / 10);
    // a fake "charge vault" is rejected
    let fake = Address::new_unique();
    e.svm.set_account(fake, Account { lamports: 100 * SOL, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let ix = sync_ix(&e, fake);
    assert!(err_code(&send(&mut e, ix, &payer)).contains("Custom(6005)"));
    assert_eq!(u64_at(&cfg(&e), OFF_STATE + 16), SOL / 2);
}

#[test]
fn nobody_can_take_vault_funds() {
    let mut e = initialized();
    let charge = pda(&[b"charge"], &e.pid);
    let burn = pda(&[b"burn"], &e.pid);
    let rent0 = e.svm.minimum_balance_for_rent_exemption(0);
    e.svm.set_account(charge, Account { lamports: rent0 + 5 * SOL, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
    let before = (e.svm.get_balance(&charge), e.svm.get_balance(&burn));
    let att = e.attacker.insecure_clone();
    let op = e.operator.insecure_clone();
    // 1) direct system transfer out of the PDA: impossible without the program's signature
    let steal = Instruction::new_with_bytes(SYSTEM, &{ let mut d = 2u32.to_le_bytes().to_vec(); d.extend((5 * SOL).to_le_bytes()); d },
        vec![AccountMeta::new(charge, true), AccountMeta::new(att.pubkey(), false)]);
    let tx = Transaction::new_unsigned(Message::new(&[steal], Some(&att.pubkey())));
    assert!(tx.message.header.num_required_signatures == 2); // PDA cannot sign → tx can't even be signed
    // 2) every instruction tag with attacker or operator keys, vaults passed in every position
    for tag in 0u8..=255 {
        for signer in [&att, &op] {
            let mut d = vec![tag]; d.extend([0u8; 160]);
            let ix = Instruction::new_with_bytes(e.pid, &d, vec![
                AccountMeta::new(signer.pubkey(), true), AccountMeta::new(charge, false), AccountMeta::new(burn, false),
                AccountMeta::new(pda(&[b"config"], &e.pid), false), AccountMeta::new_readonly(SYSTEM, false),
                AccountMeta::new(att.pubkey(), false)]);
            let _ = send(&mut e, ix, signer);
        }
    }
    assert_eq!((e.svm.get_balance(&charge), e.svm.get_balance(&burn)), before, "vault balances must not change");
}

// ---------------- discharge_begin ----------------
fn begin_ix(e: &Env, payer: &Address, selector: &Address, n: u64, rebirth: Option<Address>) -> Instruction {
    let mut d = vec![5u8];
    d.extend(Address::new_unique().as_ref()); // original mint
    d.extend([7u8; 32]); d.extend([9u8; 32]);  // result hash, airdrop root
    for t in [&b"GATO Reborn"[..], &b"GATOREBORN"[..], &b"https://usedefib.com/meta/0.json"[..]] { d.push(t.len() as u8); d.extend(t); }
    let n_le = n.to_le_bytes();
    Instruction::new_with_bytes(e.pid, &d, vec![
        AccountMeta::new(*payer, true), AccountMeta::new_readonly(*selector, true),
        AccountMeta::new(pda(&[b"config"], &e.pid), false), AccountMeta::new(pda(&[b"charge"], &e.pid), false),
        AccountMeta::new(rebirth.unwrap_or_else(|| pda(&[b"rebirth", &n_le], &e.pid)), false),
        AccountMeta::new(pda(&[b"escrow", &n_le], &e.pid), false), AccountMeta::new_readonly(SYSTEM, false),
    ])
}

fn send2(e: &mut Env, ix: Instruction, payer: &Keypair, other: &Keypair) -> Result<(), String> {
    let tx = Transaction::new(&[payer, other], Message::new(&[ix], Some(&payer.pubkey())), e.svm.latest_blockhash());
    let r = e.svm.send_transaction(tx).map(|_| ()).map_err(|f| format!("{:?} {}", f.err, f.meta.logs.join(" | ")));
    e.svm.expire_blockhash();
    r
}

fn fund_charge(e: &mut Env, lamports: u64) {
    let charge = pda(&[b"charge"], &e.pid);
    let rent0 = e.svm.minimum_balance_for_rent_exemption(0);
    e.svm.set_account(charge, Account { lamports: rent0 + lamports, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 }).unwrap();
}

#[test]
fn discharge_begin_rules() {
    let mut e = initialized();
    let (payer, sel, att, op) = (e.attacker.insecure_clone(), e.selector.insecure_clone(), Keypair::new(), e.operator.insecure_clone());
    e.svm.airdrop(&att.pubkey(), SOL).unwrap();
    let charge = pda(&[b"charge"], &e.pid);
    let rent0 = e.svm.minimum_balance_for_rent_exemption(0);

    // below threshold (0.1 SOL)
    fund_charge(&mut e, SOL / 20);
    let ix = begin_ix(&e, &payer.pubkey(), &sel.pubkey(), 0, None);
    assert!(err_code(&send2(&mut e, ix, &payer, &sel)).contains("Custom(6011)"));

    fund_charge(&mut e, SOL / 4);
    // wrong selector
    let ix = begin_ix(&e, &payer.pubkey(), &att.pubkey(), 0, None);
    assert!(err_code(&send2(&mut e, ix, &payer, &att)).contains("Custom(6001)"));
    // forged rebirth address
    let ix = begin_ix(&e, &payer.pubkey(), &sel.pubkey(), 0, Some(Address::new_unique()));
    assert!(send2(&mut e, ix, &payer, &sel).is_err());
    // paused
    let ix = op_ix(&e, &op.pubkey(), 3, &[1]); send(&mut e, ix, &op).unwrap();
    let ix = begin_ix(&e, &payer.pubkey(), &sel.pubkey(), 0, None);
    assert!(err_code(&send2(&mut e, ix, &payer, &sel)).contains("Custom(6004)"));
    let ix = op_ix(&e, &op.pubkey(), 3, &[0]); send(&mut e, ix, &op).unwrap();
    assert_eq!(e.svm.get_balance(&charge), Some(rent0 + SOL / 4), "failed attempts must not move funds");

    // success
    let ix = begin_ix(&e, &payer.pubkey(), &sel.pubkey(), 0, None);
    send2(&mut e, ix, &payer, &sel).unwrap();
    let rebirth_acc = e.svm.get_account(&pda(&[b"rebirth", &0u64.to_le_bytes()], &e.pid)).unwrap();
    let escrow = e.svm.get_balance(&pda(&[b"escrow", &0u64.to_le_bytes()], &e.pid)).unwrap();
    assert_eq!(e.svm.get_balance(&charge), Some(rent0), "charge emptied down to its rent base");
    assert_eq!(escrow + rebirth_acc.lamports, SOL / 4, "nothing lost: escrow + rebirth rent = charge");
    assert_eq!(rebirth_acc.owner, e.pid);
    let d = cfg(&e);
    assert_eq!(u64_at(&d, OFF_STATE + 40), 1, "discharges");
    assert_eq!(u64_at(&d, OFF_STATE + 16), 0, "accounted reset");

    // replay of the same discharge (n=0) is impossible; next one is n=1 and needs a new charge
    let ix = begin_ix(&e, &payer.pubkey(), &sel.pubkey(), 0, None);
    assert!(send2(&mut e, ix, &payer, &sel).is_err());
    fund_charge(&mut e, SOL);
    let ix = begin_ix(&e, &payer.pubkey(), &sel.pubkey(), 1, None);
    send2(&mut e, ix, &payer, &sel).unwrap();
    assert_eq!(u64_at(&cfg(&e), OFF_STATE + 40), 2);
}
