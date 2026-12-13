//! burn_defib — permissionless. The burn vault (20% of every Reborn's creator fees) buys $DEFIB
//! and burns everything it bought. Only possible after the operator set the $DEFIB mint (once).
//! Logs `burn:<sol_lamports>:<tokens>`.
use crate::{error::DefibError, heart::{cpi_slice, log, token_balance}, launch::*, *};
use pinocchio::{
    cpi::{invoke_signed, Seed, Signer},
    instruction::{InstructionAccount, InstructionView},
};

const D_BUY_EXACT_SOL_IN: [u8; 8] = [56, 252, 116, 8, 158, 223, 205, 95];
/// Below this the trade fees aren't worth it; the vault keeps accumulating.
pub const MIN_BURN_BUY: u64 = 10_000_000; // 0.01 SOL
const N_FIXED: usize = 8;
const N_ATA: usize = 6;
const N_BUY: usize = 18;

/// accounts: [payer (s,w), config, burn_vault (w), defib_mint (w), burn_ata (w), bonding_curve | canonical pool, system, token program of the mint]
///   + mode 1 (curve): ATA create (6) + pump buy (18) + ATA program
///   + mode 3 (PumpSwap): WSOL ATA create (6) + base ATA create (6) + pump_amm buy (n)
/// data: mode u8, [n u8 for mode 3]
/// Buy the (already checked) $DEFIB mint with `amt` lamports of the PDA `vault` (signing with `vault_seeds`) into its
/// ATA `ata`: mode 1 = bonding curve (ATA create (6) + pump buy (18)), mode 3 = canonical PumpSwap pool
/// (WSOL ATA (6) + base ATA (6) + pump_amm buy (n)). Price is read on-chain; 2% slippage guard. Returns tokens bought.
#[allow(clippy::too_many_arguments)]
pub(crate) fn buy_defib(vault: &AccountView, vault_seeds: &[&[u8]], mint: &AccountView, ata: &AccountView, curve: &AccountView,
                        token: &AccountView, segs: &[AccountView], mode: u8, n_amm: usize, amt: u64) -> Result<u64, ProgramError> {
    if !crate::amm::is_token_program(token.address()) || !mint.owned_by(token.address()) { return Err(DefibError::BadProgram.into()); }
    let (vtok, vsol) = if mode == 3 {
        crate::amm::check_pool(curve, mint.address())?; // `curve` slot holds the canonical PumpSwap pool
        crate::amm::reserves(curve, &segs[2 * crate::amm::N_ATA..2 * crate::amm::N_ATA + n_amm])?
    } else {
        let (curve_addr, _) = Address::find_program_address(&[b"bonding-curve", mint.address().as_ref()], &PUMP);
        if curve.address() != &curve_addr || !curve.owned_by(&PUMP) { return Err(DefibError::BadPda.into()); }
        let d = curve.try_borrow()?;
        if d.len() < 49 { return Err(DefibError::BadAccountData.into()); }
        if d[48] != 0 { return Err(DefibError::WrongStage.into()); } // migrated → mode 3
        (u64::from_le_bytes(d[8..16].try_into().unwrap()) as u128, u64::from_le_bytes(d[16..24].try_into().unwrap()) as u128)
    };
    if vtok == 0 || vsol == 0 { return Err(DefibError::BadAccountData.into()); }
    let vaddr = *vault.address();
    let (want_ata, _) = Address::find_program_address(&[vaddr.as_ref(), token.address().as_ref(), mint.address().as_ref()], &ATA_PROGRAM);
    if ata.address() != &want_ata { return Err(DefibError::BadPda.into()); }
    let net = amt as u128 * 9_875 / 10_000;
    let expected = vtok - vsol * vtok / (vsol + net);
    let min_out = (expected * 9_800 / 10_000).max(1) as u64;
    let before = token_balance(ata);
    if mode == 3 {
        crate::amm::buy(vault, vault_seeds, ata, mint.address(), segs, n_amm, amt, min_out)?;
    } else {
        let (s_ata, rest) = segs.split_at(N_ATA);
        let s_buy = &rest[..N_BUY];
        let same = |a: &AccountView, b: &Address| a.address() == b;
        if !same(&s_ata[0], &vaddr) || !same(&s_ata[1], ata.address()) || !same(&s_ata[2], &vaddr) || !same(&s_ata[3], mint.address())
            || !same(&s_buy[2], mint.address()) || !same(&s_buy[5], ata.address()) || !same(&s_buy[6], &vaddr) || !same(&s_buy[11], &PUMP)
        { return Err(DefibError::BadPda.into()); }
        let seeds: Vec<Seed> = vault_seeds.iter().map(|s| Seed::from(*s)).collect();
        cpi_slice(&ATA_PROGRAM, &[1], s_ata, &vaddr, &seeds)?;
        let mut d = [0u8; 26];
        d[..8].copy_from_slice(&D_BUY_EXACT_SOL_IN);
        d[8..16].copy_from_slice(&amt.to_le_bytes());
        d[16..24].copy_from_slice(&min_out.to_le_bytes());
        cpi_slice(&PUMP, &d, s_buy, &vaddr, &seeds)?;
    }
    Ok(token_balance(ata).saturating_sub(before))
}

pub fn burn_defib(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let mode = *data.first().ok_or(ProgramError::InvalidInstructionData)?;
    if mode == 4 { return burn_held(program_id, accounts); }
    let n_amm = data.get(1).copied().unwrap_or(0) as usize;
    let need = match mode {
        1 => N_FIXED + N_ATA + N_BUY + 1,
        3 if n_amm >= 17 => N_FIXED + 2 * crate::amm::N_ATA + n_amm,
        _ => return Err(ProgramError::InvalidInstructionData),
    };
    if accounts.len() < need { return Err(ProgramError::NotEnoughAccountKeys); }
    let (fixed, segs) = accounts.split_at_mut(N_FIXED);
    let [_payer, config, vault, mint, ata, curve, _system, token] = fixed else { return Err(ProgramError::NotEnoughAccountKeys) };
    let cfg = load_config(program_id, config)?;
    if cfg.paused { return Err(DefibError::Paused.into()); }
    if !cfg.defib_mint_set || mint.address() != &cfg.defib_mint { return Err(DefibError::BadAccountData.into()); }
    expect_pda(vault, &[SEED_BURN], cfg.burn_bump, program_id)?;
    let rent = Rent::get()?;
    // vault base + its ATA + buffer for accounts pump creates for a new buyer (≈0.00095 SOL)
    let keep = rent.try_minimum_balance(0)? + rent.try_minimum_balance(170)? + crate::launch::TRADE_BUFFER;
    let amt = vault.lamports().saturating_sub(keep);
    if amt < MIN_BURN_BUY { return Err(DefibError::BelowThreshold.into()); }
    let bb = [cfg.burn_bump];
    let seeds = [Seed::from(SEED_BURN), Seed::from(&bb)];
    let vaddr = *vault.address();
    let bought = buy_defib(vault, &[SEED_BURN, &bb], mint, ata, curve, token, segs, mode, n_amm, amt)?;
    // burn everything the vault holds (incl. any dust from earlier)
    let all = token_balance(ata);
    if all > 0 {
        let mut d = [0u8; 10];
        d[0] = 15; // BurnChecked
        d[1..9].copy_from_slice(&all.to_le_bytes());
        d[9] = 6;
        let metas = [InstructionAccount::writable(ata.address()), InstructionAccount::writable(mint.address()), InstructionAccount::readonly_signer(&vaddr)];
        let ix = InstructionView { program_id: token.address(), data: &d, accounts: &metas };
        invoke_signed(&ix, &[&*ata, &*mint, &*vault], &[Signer::from(&seeds)])?;
    }
    log(&format!("burn:{amt}:{bought}"));
    Ok(())
}

/// Mode 4 (feature QUOTE_ASSETS): the burn vault already holds $DEFIB (fee share of coins quoted in $DEFIB arrives
/// as tokens) — burn all of it directly, no swap. accounts: [payer (s,w), config, burn_vault, defib_mint (w), burn_ata (w), token program]
fn burn_held(program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
    let [_payer, config, vault, mint, ata, token, ..] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    let cfg = load_config(program_id, config)?;
    if cfg.paused { return Err(DefibError::Paused.into()); }
    if cfg.features & FEATURE_QUOTE_ASSETS == 0 { return Err(DefibError::WrongStage.into()); }
    if !cfg.defib_mint_set || mint.address() != &cfg.defib_mint { return Err(DefibError::BadAccountData.into()); }
    expect_pda(vault, &[SEED_BURN], cfg.burn_bump, program_id)?;
    if !crate::amm::is_token_program(token.address()) || !mint.owned_by(token.address()) { return Err(DefibError::BadProgram.into()); }
    let (want_ata, _) = Address::find_program_address(&[vault.address().as_ref(), token.address().as_ref(), mint.address().as_ref()], &ATA_PROGRAM);
    if ata.address() != &want_ata { return Err(DefibError::BadPda.into()); }
    let all = token_balance(ata);
    if all == 0 { return Err(DefibError::BelowThreshold.into()); }
    let bb = [cfg.burn_bump];
    let seeds = [Seed::from(SEED_BURN), Seed::from(&bb)];
    let mut d = [0u8; 10];
    d[0] = 15; // BurnChecked
    d[1..9].copy_from_slice(&all.to_le_bytes());
    d[9] = 6;
    let metas = [InstructionAccount::writable(ata.address()), InstructionAccount::writable(mint.address()), InstructionAccount::readonly_signer(vault.address())];
    let ix = InstructionView { program_id: token.address(), data: &d, accounts: &metas };
    invoke_signed(&ix, &[&*ata, &*mint, &*vault], &[Signer::from(&seeds)])?;
    log(&format!("burn:0:{all}"));
    Ok(())
}
