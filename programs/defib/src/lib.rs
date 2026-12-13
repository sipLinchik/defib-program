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
pub mod error;
pub mod state;
pub mod sys;

use error::DefibError;
use pinocchio::{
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
}

pub fn process_instruction(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let (&tag, rest) = data.split_first().ok_or(ProgramError::InvalidInstructionData)?;
    match tag {
        0 => initialize(program_id, accounts, rest),
        1 => set_params(program_id, accounts, rest),
        2 => set_defib_mint(program_id, accounts, rest),
        3 => set_pause(program_id, accounts, rest),
        4 => sync_charge(program_id, accounts),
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
        last_sync_ts: now, last_discharge_ts: now, discharges: 0,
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
