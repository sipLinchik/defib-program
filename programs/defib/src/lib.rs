//! Defib on-chain program.
//!
//! Money moves only by program rules. There is **no withdraw instruction**: SOL and tokens
//! held by program PDAs can leave only into pump.fun / PumpSwap (buys), heart vaults,
//! airdrop recipients committed by hash, and burns.
//!
//! Roles: `operator` (server hot key) may tune parameters inside compiled bounds, pause, and
//! set the $DEFIB mint exactly once. `selector` (server hot key) may only name the coin and
//! the airdrop list of a discharge. Neither can move SOL out of the vaults.
#![allow(clippy::manual_range_contains)]

pub mod charge;
pub mod airdrop;
pub mod amm;
pub mod burn;
pub mod error;
pub mod heart;
pub mod launch;
pub mod quote_launch;
pub mod state;
pub mod sys;

use error::DefibError;
use pinocchio::{
    cpi::{Seed, Signer},
    error::ProgramError,
    sysvars::{clock::Clock, rent::Rent, Sysvar},
    AccountView, Address, ProgramResult,
};
use state::*;

#[cfg(not(feature = "no-entrypoint"))]
pinocchio::entrypoint!(process_instruction);

pub const BPF_LOADER_UPGRADEABLE: Address = Address::new_from_array([2, 168, 246, 145, 78, 136, 161, 176, 226, 16, 21, 62, 247, 99, 174, 43, 0, 194, 185, 61, 22, 193, 36, 210, 192, 83, 122, 16, 4, 128, 0, 0]); // BPFLoaderUpgradeab1e11111111111111111111111
pub const SYSTEM_PROGRAM: Address = Address::new_from_array([0; 32]); // 11111111111111111111111111111111

#[repr(u8)]
pub enum Ix {
    Initialize = 0,
    SetParams = 1,
    SetDefibMint = 2,
    SetPause = 3,
    SyncCharge = 4,
    DischargeBegin = 5,
    DischargeLaunch = 6,
    Airdrop = 7,
    HeartTick = 8,
    BurnDefib = 9,
    InitHeart = 10,
    SetFeatures = 11,
    DischargeQuoteBuy = 12,
    DischargeLaunchQuoted = 13,
}

pub fn process_instruction(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let (&tag, rest) = data.split_first().ok_or(ProgramError::InvalidInstructionData)?;
    match tag {
        0 => initialize(program_id, accounts, rest),
        1 => set_params(program_id, accounts, rest),
        2 => set_defib_mint(program_id, accounts, rest),
        3 => set_pause(program_id, accounts, rest),
        4 => sync_charge(program_id, accounts),
        5 => discharge_begin(program_id, accounts, rest),
        6 => launch::discharge_launch(program_id, accounts, rest),
        7 => airdrop::airdrop(program_id, accounts, rest),
        8 => heart::heart_tick(program_id, accounts, rest),
        9 => burn::burn_defib(program_id, accounts, rest),
        10 => launch::init_heart(program_id, accounts),
        11 => set_features(program_id, accounts, rest),
        12 => quote_launch::discharge_quote_buy(program_id, accounts, rest),
        13 => quote_launch::discharge_launch_quoted(program_id, accounts, rest),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

// ---------------- helpers ----------------

pub fn find_pda(seeds: &[&[u8]], program_id: &Address) -> (Address, u8) {
    Address::find_program_address(seeds, program_id)
}

fn expect_pda(acc: &AccountView, seeds: &[&[u8]], bump: u8, program_id: &Address) -> ProgramResult {
    let b = [bump];
    let mut s: [&[u8]; 4] = [&[]; 4];
    let n = seeds.len();
    s[..n].copy_from_slice(seeds);
    s[n] = &b;
    let addr = Address::create_program_address(&s[..=n], program_id).map_err(|_| DefibError::BadPda)?;
    if acc.address() != &addr { return Err(DefibError::BadPda.into()); }
    Ok(())
}

/// Load config, verifying owner and PDA.
fn load_config(program_id: &Address, acc: &AccountView) -> Result<Config, ProgramError> {
    if !acc.owned_by(program_id) { return Err(DefibError::BadOwner.into()); }
    let cfg = Config::load(&acc.try_borrow()?)?;
    expect_pda(acc, &[SEED_CONFIG], cfg.bump, program_id)?;
    Ok(cfg)
}

fn save_config(acc: &mut AccountView, cfg: &Config) -> ProgramResult {
    cfg.store(&mut acc.try_borrow_mut()?)
}

fn require_signer(acc: &AccountView) -> ProgramResult {
    if acc.is_signer() { Ok(()) } else { Err(ProgramError::MissingRequiredSignature) }
}

// ---------------- instructions ----------------

/// initialize(operator, selector, params)
/// accounts: [authority (s,w), config (w), charge_vault (w), burn_vault (w), program_data, system_program]
/// Only the program's upgrade authority can initialize (prevents front-running after deploy).
fn initialize(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let [authority, config, charge, burn, program_data, _system, ..] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    require_signer(authority)?;
    // upgrade authority check: ProgramData = [u32 tag=3][u64 slot][u8 option][32 authority]
    let (pd_addr, _) = Address::find_program_address(&[program_id.as_ref()], &BPF_LOADER_UPGRADEABLE);
    if program_data.address() != &pd_addr || !program_data.owned_by(&BPF_LOADER_UPGRADEABLE) {
        return Err(DefibError::BadPda.into());
    }
    {
        let d = program_data.try_borrow()?;
        if d.len() < 45 || d[0..4] != 3u32.to_le_bytes() || d[12] != 1 || &d[13..45] != authority.address().as_ref() {
            return Err(DefibError::NotUpgradeAuthority.into());
        }
    }
    if !config.is_data_empty() || config.lamports() > 0 { return Err(DefibError::AlreadyInitialized.into()); }

    let mut r = Reader::new(data);
    let operator = r.addr()?;
    let selector = r.addr()?;
    let params = Params::read(&mut r)?;
    params.validate()?;

    let (cfg_addr, bump) = find_pda(&[SEED_CONFIG], program_id);
    let (charge_addr, charge_bump) = find_pda(&[SEED_CHARGE], program_id);
    let (burn_addr, burn_bump) = find_pda(&[SEED_BURN], program_id);
    if config.address() != &cfg_addr || charge.address() != &charge_addr || burn.address() != &burn_addr {
        return Err(DefibError::BadPda.into());
    }
    let rent = Rent::get()?;
    sys::create_pda_account(authority, config, rent.try_minimum_balance(CONFIG_LEN)?, CONFIG_LEN as u64, program_id,
        &[SEED_CONFIG, &[bump]])?;
    // vaults are plain system accounts holding SOL (so pump can pay them / debit them in CPI).
    let base = rent.try_minimum_balance(0)?;
    for v in [&*charge, &*burn] {
        if v.lamports() < base { sys::transfer(authority, v, base - v.lamports())?; }
    }
    let now = Clock::get()?.unix_timestamp;
    let cfg = Config {
        bump, charge_bump, burn_bump, paused: false, defib_mint_set: false, operator, selector,
        defib_mint: Address::default(), params, threshold: params.t_min, ema_flow_lpm: 0, accounted: 0,
        last_sync_ts: now, last_discharge_ts: now, discharges: 0, features: 0,
    };
    save_config(config, &cfg)
}

/// set_params(params) — operator only, bounds enforced.
/// accounts: [operator (s), config (w)]
fn set_params(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let [operator, config, ..] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    let mut cfg = load_config(program_id, config)?;
    require_signer(operator)?;
    if operator.address() != &cfg.operator { return Err(DefibError::NotOperator.into()); }
    let params = Params::read(&mut Reader::new(data))?;
    params.validate()?;
    cfg.params = params;
    cfg.threshold = cfg.threshold.clamp(params.t_min, params.t_max);
    save_config(config, &cfg)
}

/// set_defib_mint(mint) — operator only, exactly once. After that the buyback target is immutable.
/// accounts: [operator (s), config (w)]
fn set_defib_mint(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let [operator, config, ..] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    let mut cfg = load_config(program_id, config)?;
    require_signer(operator)?;
    if operator.address() != &cfg.operator { return Err(DefibError::NotOperator.into()); }
    if cfg.defib_mint_set { return Err(DefibError::DefibMintAlreadySet.into()); }
    cfg.defib_mint = Reader::new(data).addr()?;
    cfg.defib_mint_set = true;
    save_config(config, &cfg)
}

/// set_pause(paused: u8) — operator only. Pause stops discharges and heart trades; it never moves funds.
/// accounts: [operator (s), config (w)]
fn set_pause(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let [operator, config, ..] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    let mut cfg = load_config(program_id, config)?;
    require_signer(operator)?;
    if operator.address() != &cfg.operator { return Err(DefibError::NotOperator.into()); }
    cfg.paused = *data.first().ok_or(ProgramError::InvalidInstructionData)? != 0;
    save_config(config, &cfg)
}

/// sync_charge — permissionless. Accounts new inflow into the charge vault, updates the
/// inflow EMA and applies quiet easing of the threshold.
/// accounts: [config (w), charge_vault]
fn sync_charge(program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
    let [config, charge, ..] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    let mut cfg = load_config(program_id, config)?;
    expect_pda(charge, &[SEED_CHARGE], cfg.charge_bump, program_id)?;
    let now = Clock::get()?.unix_timestamp;
    let base = Rent::get()?.try_minimum_balance(0)?;
    let level = charge.lamports().saturating_sub(base);
    let delta = level.saturating_sub(cfg.accounted);
    let dt = (now - cfg.last_sync_ts).max(0) as u64;
    if dt > 0 || delta > 0 {
        cfg.ema_flow_lpm = charge::update_ema(cfg.ema_flow_lpm, delta, dt, cfg.params.half_life_secs);
        cfg.accounted = level;
        cfg.last_sync_ts = now;
    }
    let (t, ts) = charge::quiet_ease(cfg.threshold, cfg.last_discharge_ts, now, &cfg.params);
    cfg.threshold = t;
    cfg.last_discharge_ts = ts;
    save_config(config, &cfg)
}

/// discharge_begin(original_mint, result_hash, airdrop_root, name, symbol, uri) — selector signs the
/// choice; anyone pays the tx fee. Requires charge ≥ threshold and not paused. Moves the whole charge
/// into escrow PDA ["escrow", n] (only `discharge_launch` can spend it: pump buy + heart capital),
/// records the Rebirth and recomputes the threshold.
/// accounts: [payer (s,w), selector (s), config (w), charge_vault (w), rebirth (w), escrow (w), system_program]
fn discharge_begin(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let [_payer, selector, config, charge, rebirth, escrow, _system, ..] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let mut cfg = load_config(program_id, config)?;
    if cfg.paused { return Err(DefibError::Paused.into()); }
    require_signer(selector)?;
    if selector.address() != &cfg.selector { return Err(DefibError::NotSelector.into()); }
    expect_pda(charge, &[SEED_CHARGE], cfg.charge_bump, program_id)?;

    let mut r = Reader::new(data);
    let original_mint = r.addr()?;
    let result_hash = r.addr()?.to_bytes();
    let airdrop_root = r.addr()?.to_bytes();
    let mut text = |max: usize| -> Result<([u8; URI_MAX], u8), ProgramError> {
        let len = r.u8()? as usize;
        if len == 0 || len > max { return Err(ProgramError::InvalidInstructionData); }
        let mut buf = [0u8; URI_MAX];
        buf[..len].copy_from_slice(r.bytes(len)?);
        Ok((buf, len as u8))
    };
    let (name_b, name_len) = text(NAME_MAX)?;
    let (sym_b, symbol_len) = text(SYMBOL_MAX)?;
    let (uri, uri_len) = text(URI_MAX)?;

    let rent = Rent::get()?;
    let base = rent.try_minimum_balance(0)?;
    let rebirth_rent = rent.try_minimum_balance(REBIRTH_LEN)?;
    let level = charge.lamports().saturating_sub(base);
    if level < cfg.threshold { return Err(DefibError::BelowThreshold.into()); }

    let n = cfg.discharges;
    let n_le = n.to_le_bytes();
    let (rb_addr, rb_bump) = find_pda(&[SEED_REBIRTH, &n_le], program_id);
    let (es_addr, es_bump) = find_pda(&[SEED_ESCROW, &n_le], program_id);
    if rebirth.address() != &rb_addr || escrow.address() != &es_addr { return Err(DefibError::BadPda.into()); }

    // the Rebirth record is paid from the charge (discharge overhead); the rest goes to escrow
    let cb = [cfg.charge_bump];
    let charge_seeds = [Seed::from(SEED_CHARGE), Seed::from(&cb)];
    let rbb = [rb_bump];
    let rebirth_seeds = [Seed::from(SEED_REBIRTH), Seed::from(&n_le), Seed::from(&rbb)];
    sys::create_account_signed(charge, rebirth, rebirth_rent, REBIRTH_LEN as u64, program_id,
        &[Signer::from(&charge_seeds), Signer::from(&rebirth_seeds)])?;
    let amount = level.checked_sub(rebirth_rent).ok_or(DefibError::MathOverflow)?;
    sys::transfer_signed(charge, escrow, amount, &[SEED_CHARGE, &cb])?;

    let now = Clock::get()?.unix_timestamp;
    let mut name = [0u8; NAME_MAX]; name.copy_from_slice(&name_b[..NAME_MAX]);
    let mut symbol = [0u8; SYMBOL_MAX]; symbol.copy_from_slice(&sym_b[..SYMBOL_MAX]);
    let rb = Rebirth {
        bump: rb_bump, escrow_bump: es_bump, stage: Stage::Begun as u8, n, original_mint, new_mint: Address::default(),
        result_hash, airdrop_root, escrow_amount: amount, created_ts: now, name, name_len, symbol, symbol_len, uri, uri_len,
        airdrop_done: 0, airdrop_total: 0,
    };
    rb.store(&mut rebirth.try_borrow_mut()?)?;

    cfg.threshold = charge::next_threshold(cfg.threshold, cfg.ema_flow_lpm, &cfg.params);
    cfg.discharges = n + 1;
    cfg.accounted = 0;
    cfg.last_discharge_ts = now;
    cfg.last_sync_ts = now;
    save_config(config, &cfg)
}

/// set_features(bits: u64) — operator only. Switches optional, generic capabilities (e.g. coins quoted in a token).
/// Never moves funds and never changes fee splits; unknown bits are rejected.
/// accounts: [operator (s), config (w)]
fn set_features(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let [operator, config, ..] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    let mut cfg = load_config(program_id, config)?;
    require_signer(operator)?;
    if operator.address() != &cfg.operator { return Err(DefibError::NotOperator.into()); }
    let bits = Reader::new(data).u64()?;
    if bits & !FEATURES_KNOWN != 0 { return Err(DefibError::ParamOutOfBounds.into()); }
    cfg.features = bits;
    save_config(config, &cfg)
}
