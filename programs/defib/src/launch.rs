//! discharge_launch — one atomic instruction (no sniping window between create and first buy):
//!   1. pump.create_v2            payer = creator = escrow PDA of Rebirth(n)
//!   2. pump_fees.create_fee_sharing_config
//!   3. pump_fees.update_fee_shares → [heart vault 80% / burn vault 20%]  (allowed once → locked)
//!   4. ATA(escrow, new mint) + pump.buy_exact_sol_in from escrow (tokens for the airdrop)
//!   5. heart capital: rest of escrow (minus airdrop reserve) → heart vault; heart state created
//! The program builds every CPI's data itself and checks program ids; the crank only supplies
//! accounts. After the CPIs the resulting state is verified (curve creator, locked shares).
use crate::{error::DefibError, state::*, sys, *};
use pinocchio::{
    cpi::{invoke_signed_with_slice, Seed, Signer},
    instruction::{InstructionAccount, InstructionView},
};

pub const PUMP: Address = Address::new_from_array([1, 86, 224, 246, 147, 102, 90, 207, 68, 219, 21, 104, 191, 23, 91, 170, 81, 137, 203, 151, 245, 210, 255, 59, 101, 93, 43, 182, 253, 109, 24, 176]); // 6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P
pub const PUMP_FEES: Address = Address::new_from_array([12, 53, 255, 169, 5, 90, 142, 86, 141, 168, 247, 188, 7, 86, 21, 39, 76, 241, 201, 44, 164, 31, 64, 0, 156, 81, 106, 164, 20, 194, 124, 112]); // pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ
pub const ATA_PROGRAM: Address = Address::new_from_array([140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218, 255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89]); // ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL

pub const TOKEN_2022: Address = Address::new_from_array([6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77, 131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252]); // TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb

const D_CREATE_V2: [u8; 8] = [214, 144, 76, 236, 95, 139, 49, 180];
const D_BUY_EXACT_SOL_IN: [u8; 8] = [56, 252, 116, 8, 158, 223, 205, 95];
const D_CREATE_SHARING: [u8; 8] = [195, 78, 86, 76, 111, 52, 251, 213];
const D_UPDATE_SHARES: [u8; 8] = [189, 13, 136, 99, 187, 164, 237, 35];
const D_SHARING_ACCOUNT: [u8; 8] = [216, 74, 9, 0, 56, 140, 93, 75];

// account-list lengths of the pump instructions (pump-sdk 4.3.1, mainnet 13.12.2026)
pub const N_CREATE: usize = 16;
pub const N_SHARING: usize = 13;
pub const N_SHARES: usize = 19;
pub const N_ATA: usize = 6;
pub const N_BUY: usize = 18;
const N_FIXED: usize = 9;

/// Extra lamports a buyer must hold beyond the trade: pump creates per-user accounts on first buy.
pub const TRADE_BUFFER: u64 = 3_000_000;
pub const HEART_HEART_BPS: u16 = 8_000;
pub const HEART_BURN_BPS: u16 = 2_000;
pub const SEED_HEART: &[u8] = b"heart";
pub const SEED_HEART_STATE: &[u8] = b"heart_state";
pub const HEART_STATE_DISC: u8 = 0xD3;
pub const HEART_STATE_LEN: usize = 160;
/// ATAs the airdrop may need to create (top-20: original + $DEFIB holders), reserved in escrow before the buy.
const AIRDROP_SLOTS: usize = 20;
const TOKEN22_ACCOUNT_LEN: usize = 170;

/// Invoke `program` with `accs` as the account list; `escrow` signs via its seeds.
fn cpi(program: &Address, data: &[u8], accs: &[AccountView], escrow: &Address, seeds: &[Seed]) -> ProgramResult {
    let metas: Vec<InstructionAccount> = accs
        .iter()
        .map(|a| InstructionAccount::new(a.address(), a.is_writable(), a.is_signer() || a.address() == escrow))
        .collect();
    let ix = InstructionView { program_id: program, data, accounts: &metas };
    invoke_signed_with_slice(&ix, accs, &[Signer::from(seeds)])
}

fn put_str(v: &mut Vec<u8>, s: &[u8]) {
    v.extend_from_slice(&(s.len() as u32).to_le_bytes());
    v.extend_from_slice(s);
}

/// accounts (fixed): [payer (s,w), config, rebirth (w), escrow (w), mint (s,w), heart_vault (w), heart_state (w),
///   burn_vault, system_program]
/// then segments: create_v2 (16) | create_fee_sharing_config (13) | update_fee_shares (19) | ata (6) | buy (18)
/// data: min_tokens_out u64
pub fn discharge_launch(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    if accounts.len() < N_FIXED + N_CREATE + N_SHARING + N_SHARES + N_ATA + N_BUY {
        return Err(ProgramError::NotEnoughAccountKeys);
    }
    let (fixed, segs) = accounts.split_at_mut(N_FIXED);
    let [_payer, config, rebirth, escrow, mint, heart_vault, heart_state, burn_vault, _system] = fixed else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let (s_create, rest) = segs.split_at(N_CREATE);
    let (s_sharing, rest) = rest.split_at(N_SHARING);
    let (s_shares, rest) = rest.split_at(N_SHARES);
    let (s_ata, rest) = rest.split_at(N_ATA);
    let s_buy = &rest[..N_BUY];
    let min_tokens_out = Reader::new(data).u64()?;

    let cfg = load_config(program_id, config)?;
    if cfg.paused { return Err(DefibError::Paused.into()); }
    if !rebirth.owned_by(program_id) { return Err(DefibError::BadOwner.into()); }
    let mut rb = Rebirth::load(&rebirth.try_borrow()?)?;
    if rb.stage != Stage::Begun as u8 || cfg.features & FEATURE_QUOTE_LAUNCH != 0 { return Err(DefibError::WrongStage.into()); }
    let n_le = rb.n.to_le_bytes();
    expect_pda(rebirth, &[SEED_REBIRTH, &n_le], rb.bump, program_id)?;
    expect_pda(escrow, &[SEED_ESCROW, &n_le], rb.escrow_bump, program_id)?;
    expect_pda(burn_vault, &[SEED_BURN], cfg.burn_bump, program_id)?;
    require_signer(mint)?;
    let (hv, _) = find_pda(&[SEED_HEART, mint.address().as_ref()], program_id);
    let (hs, hs_bump) = find_pda(&[SEED_HEART_STATE, mint.address().as_ref()], program_id);
    if heart_vault.address() != &hv || heart_state.address() != &hs { return Err(DefibError::BadPda.into()); }

    // segment sanity: the CPI targets and the roles we sign for
    let prog = |seg: &[AccountView], i: usize, want: &Address| -> ProgramResult {
        if seg.get(i).map(|a| a.address()) == Some(want) { Ok(()) } else { Err(DefibError::BadProgram.into()) }
    };
    prog(s_create, 15, &PUMP)?;
    prog(s_sharing, 1, &PUMP_FEES)?;
    prog(s_shares, 1, &PUMP_FEES)?;
    prog(s_ata, 5, &TOKEN_2022)?; // ATA program is the CPI target; position 5 = token program
    prog(s_buy, 11, &PUMP)?;
    let same = |a: &AccountView, b: &AccountView| a.address() == b.address();
    if !same(&s_create[0], mint) || !same(&s_create[5], escrow) || !same(&s_buy[2], mint) || !same(&s_buy[6], escrow)
        || !same(&s_sharing[2], escrow) || !same(&s_sharing[4], mint) || !same(&s_shares[2], escrow) || !same(&s_shares[4], mint)
        || !same(&s_ata[0], escrow) || !same(&s_ata[2], escrow) || !same(&s_ata[3], mint)
    {
        return Err(DefibError::BadPda.into());
    }

    let eb = [rb.escrow_bump];
    let seeds = [Seed::from(SEED_ESCROW), Seed::from(&n_le), Seed::from(&eb)];
    let escrow_addr = *escrow.address();

    // 1. create_v2 (name/symbol/uri from the Rebirth record; creator = escrow)
    let mut d = Vec::with_capacity(320);
    d.extend_from_slice(&D_CREATE_V2);
    put_str(&mut d, &rb.name[..rb.name_len as usize]);
    put_str(&mut d, &rb.symbol[..rb.symbol_len as usize]);
    put_str(&mut d, &rb.uri[..rb.uri_len as usize]);
    d.extend_from_slice(escrow_addr.as_ref());
    d.push(0); // is_mayhem_mode = false
    d.push(0); // is_cashback_enabled = Some(false)
    d.extend_from_slice(&(cfg.params.creator_fee_bps as u64).to_le_bytes()); // ignored by pump on SOL quote (6091)
    d.push(0); // is_holder_reward = false
    cpi(&PUMP, &d, s_create, &escrow_addr, &seeds)?;

    // curve must exist, be pump-owned and have escrow as creator
    let curve = &s_create[2];
    let (curve_addr, _) = Address::find_program_address(&[b"bonding-curve", mint.address().as_ref()], &PUMP);
    if curve.address() != &curve_addr || !curve.owned_by(&PUMP) { return Err(DefibError::BadPda.into()); }
    if curve.try_borrow()?.get(49..81) != Some(escrow_addr.as_ref()) { return Err(DefibError::BadAccountData.into()); }

    // heart + burn recipients must exist (rent-exempt) before shares can be distributed to them
    let rent = Rent::get()?;
    let base = rent.try_minimum_balance(0)?;
    if heart_vault.lamports() < base { sys::transfer_signed(escrow, heart_vault, base - heart_vault.lamports(), &[SEED_ESCROW, &n_le, &eb])?; }

    // 2-3. fee sharing → lock [heart 80 / burn 20]
    cpi(&PUMP_FEES, &D_CREATE_SHARING, s_sharing, &escrow_addr, &seeds)?;
    let mut d = Vec::with_capacity(8 + 4 + 2 * 34);
    d.extend_from_slice(&D_UPDATE_SHARES);
    d.extend_from_slice(&2u32.to_le_bytes());
    d.extend_from_slice(heart_vault.address().as_ref()); d.extend_from_slice(&HEART_HEART_BPS.to_le_bytes());
    d.extend_from_slice(burn_vault.address().as_ref()); d.extend_from_slice(&HEART_BURN_BPS.to_le_bytes());
    cpi(&PUMP_FEES, &d, s_shares, &escrow_addr, &seeds)?;
    verify_locked(&s_sharing[5], mint.address(), heart_vault.address(), burn_vault.address())?;

    // 4. ATA for escrow + first buy (exact SOL in), keeping the airdrop reserve
    cpi(&ATA_PROGRAM, &[1], s_ata, &escrow_addr, &seeds)?;
    let reserve = base + rent.try_minimum_balance(TOKEN22_ACCOUNT_LEN)? * AIRDROP_SLOTS as u64;
    let available = escrow.lamports().saturating_sub(reserve);
    let buy_sol = (available as u128 * (10_000 - cfg.params.heart_capital_bps) as u128 / 10_000) as u64;
    if buy_sol == 0 { return Err(DefibError::BelowThreshold.into()); }
    let mut d = Vec::with_capacity(26);
    d.extend_from_slice(&D_BUY_EXACT_SOL_IN);
    d.extend_from_slice(&buy_sol.to_le_bytes());
    d.extend_from_slice(&min_tokens_out.max(1).to_le_bytes());
    d.push(0); // track_volume = Some(false)
    d.push(0); // partial_fill = Some(false)
    cpi(&PUMP, &d, s_buy, &escrow_addr, &seeds)?;

    // 5. heart capital = everything above the reserve → heart vault
    let capital = escrow.lamports().saturating_sub(reserve);
    if capital > 0 { sys::transfer_signed(escrow, heart_vault, capital, &[SEED_ESCROW, &n_le, &eb])?; }
    let hsb = [hs_bump];
    let hs_seeds = [Seed::from(SEED_HEART_STATE), Seed::from(mint.address().as_ref()), Seed::from(&hsb)];
    sys::create_account_signed(escrow, heart_state, rent.try_minimum_balance(HEART_STATE_LEN)?, HEART_STATE_LEN as u64,
        program_id, &[Signer::from(&seeds), Signer::from(&hs_seeds)])?;
    {
        let mut h = heart_state.try_borrow_mut()?;
        h[0] = HEART_STATE_DISC;
        h[1] = CONFIG_VERSION;
        h[2] = hs_bump;
        h[3..35].copy_from_slice(mint.address().as_ref());
        h[35..43].copy_from_slice(&capital.to_le_bytes()); // initial capital (lamports)
    }

    rb.new_mint = *mint.address();
    rb.stage = Stage::Launched as u8;
    rb.store(&mut rebirth.try_borrow_mut()?)
}

/// pump_fees SharingConfig must be: owned by pump_fees, the canonical PDA for `mint`, admin revoked,
/// shareholders exactly [heart 8000, burn 2000].
pub fn verify_locked(sc: &AccountView, mint: &Address, heart: &Address, burn: &Address) -> ProgramResult {
    let (want, _) = Address::find_program_address(&[b"sharing-config", mint.as_ref()], &PUMP_FEES);
    if sc.address() != &want || !sc.owned_by(&PUMP_FEES) { return Err(DefibError::BadPda.into()); }
    let d = sc.try_borrow()?;
    let ok = d.len() >= 80 + 2 * 34
        && d[0..8] == D_SHARING_ACCOUNT
        && &d[11..43] == mint.as_ref()
        && d[75] == 1
        && d[76..80] == 2u32.to_le_bytes()
        && &d[80..112] == heart.as_ref() && d[112..114] == HEART_HEART_BPS.to_le_bytes()
        && &d[114..146] == burn.as_ref() && d[146..148] == HEART_BURN_BPS.to_le_bytes();
    if ok { Ok(()) } else { Err(DefibError::BadAccountData.into()) }
}

/// init_heart — permissionless. Creates the heart for any pump coin whose creator-fee sharing is already
/// locked to exactly [heart vault 80% / burn vault 20%] (verified by reading the pump_fees account).
/// accounts: [payer (s,w), config, mint, sharing_config, heart_vault (w), heart_state (w), system]
pub fn init_heart(program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
    let [payer, config, mint, sharing, heart_vault, heart_state, _system, ..] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    require_signer(payer)?;
    let cfg = load_config(program_id, config)?;
    if cfg.paused { return Err(DefibError::Paused.into()); }
    let (burn, _) = find_pda(&[SEED_BURN], program_id);
    let (hv, _) = find_pda(&[SEED_HEART, mint.address().as_ref()], program_id);
    let (hs, hs_bump) = find_pda(&[SEED_HEART_STATE, mint.address().as_ref()], program_id);
    if heart_vault.address() != &hv || heart_state.address() != &hs { return Err(DefibError::BadPda.into()); }
    if !mint.owned_by(&TOKEN_2022) { return Err(DefibError::BadOwner.into()); }
    verify_locked(sharing, mint.address(), &hv, &burn)?;
    if !heart_state.is_data_empty() || heart_state.owned_by(program_id) { return Err(DefibError::AlreadyInitialized.into()); }
    let rent = Rent::get()?;
    let base = rent.try_minimum_balance(0)?;
    if heart_vault.lamports() < base { sys::transfer(payer, heart_vault, base - heart_vault.lamports())?; }
    let hsb = [hs_bump];
    sys::create_pda_account(payer, heart_state, rent.try_minimum_balance(HEART_STATE_LEN)?, HEART_STATE_LEN as u64, program_id,
        &[SEED_HEART_STATE, mint.address().as_ref(), &hsb])?;
    let mut h = heart_state.try_borrow_mut()?;
    h[0] = HEART_STATE_DISC;
    h[1] = CONFIG_VERSION;
    h[2] = hs_bump;
    h[3..35].copy_from_slice(mint.address().as_ref());
    Ok(())
}
