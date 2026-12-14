//! PumpSwap (pump_amm) path for hearts and the $DEFIB burn after a coin migrated off the curve.
//! The vault wraps SOL into its WSOL ATA, trades against the coin's CANONICAL pump pool
//! (PDA ["pool", 0u16, pool_authority(mint), mint, WSOL] of pump_amm, pool_authority = PDA ["pool-authority", mint] of pump),
//! and unwraps (closes the WSOL ATA) afterwards. A foreign pool cannot be substituted.
use crate::{error::DefibError, heart::cpi_slice, launch::*, sys, *};
use pinocchio::{
    cpi::{invoke_signed, Seed, Signer},
    instruction::{InstructionAccount, InstructionView},
};

pub const PUMP_AMM: Address = Address::new_from_array([12, 20, 222, 252, 130, 94, 198, 118, 148, 37, 8, 24, 187, 101, 64, 101, 244, 41, 141, 49, 86, 213, 113, 180, 212, 248, 9, 12, 24, 233, 168, 99]); // pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA
pub const WSOL: Address = Address::new_from_array([6, 155, 136, 87, 254, 171, 129, 132, 251, 104, 127, 99, 70, 24, 192, 53, 218, 196, 57, 220, 26, 235, 59, 85, 152, 160, 240, 0, 0, 0, 0, 1]); // So11111111111111111111111111111111111111112
pub const SPL_TOKEN: Address = Address::new_from_array([6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237, 95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169]); // TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA
const D_AMM_BUY_EXACT_QUOTE_IN: [u8; 8] = [198, 46, 21, 82, 180, 217, 232, 112];
const D_AMM_SELL: [u8; 8] = [51, 230, 133, 164, 1, 127, 131, 173];
pub const N_ATA: usize = 6;

pub fn is_token_program(a: &Address) -> bool { a == &TOKEN_2022 || a == &SPL_TOKEN }

/// Pool must be pump_amm-owned and the canonical pool PDA for `mint` (quoted in SOL).
pub fn check_pool(pool: &AccountView, mint: &Address) -> ProgramResult { check_pool_quoted(pool, mint, &WSOL) }

/// Pool must be pump_amm-owned and the canonical pool PDA for `mint` quoted in `quote`
/// (where pump's migrate_v2 puts a curve quoted in `quote`).
pub fn check_pool_quoted(pool: &AccountView, mint: &Address, quote: &Address) -> ProgramResult {
    let (authority, _) = Address::find_program_address(&[b"pool-authority", mint.as_ref()], &PUMP);
    let (want, _) = Address::find_program_address(&[b"pool", &0u16.to_le_bytes(), authority.as_ref(), mint.as_ref(), quote.as_ref()], &PUMP_AMM);
    if pool.address() != &want || !pool.owned_by(&PUMP_AMM) { return Err(DefibError::BadPda.into()); }
    Ok(())
}

/// (base reserve, quote reserve) from the pool's token accounts referenced by the pool account itself.
pub fn reserves(pool: &AccountView, amm: &[AccountView]) -> Result<(u128, u128), ProgramError> {
    let d = pool.try_borrow()?;
    if d.len() < 203 || amm.len() < 17 { return Err(DefibError::BadAccountData.into()); }
    if amm[0].address() != pool.address() || &d[139..171] != amm[7].address().as_ref() || &d[171..203] != amm[8].address().as_ref() {
        return Err(DefibError::BadPda.into());
    }
    let bal = |a: &AccountView| -> u128 { a.try_borrow().ok().and_then(|x| x.get(64..72).map(|b| u64::from_le_bytes(b.try_into().unwrap()) as u128)).unwrap_or(0) };
    // pump_amm prices on quote vault + virtual_quote_reserves (i128 @245; negative = fee buckets sitting in the vault)
    let virt = d.get(245..261).map(|b| i128::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
    let quote = (bal(&amm[8]) as i128).saturating_add(virt).max(0) as u128;
    Ok((bal(&amm[7]), quote))
}

fn roles(amm: &[AccountView], user: &Address, mint: &Address, base_ata: &Address, wsol_ata: &Address) -> ProgramResult {
    let ok = amm[1].address() == user && amm[3].address() == mint && amm[4].address() == &WSOL && amm[5].address() == base_ata
        && amm[6].address() == wsol_ata && amm[16].address() == &PUMP_AMM && amm[12].address() == &SPL_TOKEN && is_token_program(amm[11].address());
    if ok { Ok(()) } else { Err(DefibError::BadPda.into()) }
}
fn ata_roles(seg: &[AccountView], user: &Address, ata: &Address, mint: &Address) -> ProgramResult {
    if seg[0].address() == user && seg[1].address() == ata && seg[2].address() == user && seg[3].address() == mint { Ok(()) } else { Err(DefibError::BadPda.into()) }
}

pub fn wsol_ata_of(owner: &Address) -> Address {
    Address::find_program_address(&[owner.as_ref(), SPL_TOKEN.as_ref(), WSOL.as_ref()], &ATA_PROGRAM).0
}

fn close_wsol(wsol: &AccountView, user: &AccountView, seeds: &[Seed]) -> ProgramResult {
    let metas = [InstructionAccount::writable(wsol.address()), InstructionAccount::writable(user.address()), InstructionAccount::readonly_signer(user.address())];
    let ix = InstructionView { program_id: &SPL_TOKEN, data: &[9], accounts: &metas };
    invoke_signed(&ix, &[wsol, user, user], &[Signer::from(seeds)])
}

/// Buy `amt` lamports worth of base on the pool. segs: wsol ATA create (6) | base ATA create (6) | amm buy (n).
pub fn buy(user: &AccountView, user_seeds: &[&[u8]], base_ata: &AccountView, mint: &Address, segs: &[AccountView], n_amm: usize,
           amt: u64, min_out: u64) -> ProgramResult {
    let (s_wsol, rest) = segs.split_at(N_ATA);
    let (s_base, rest) = rest.split_at(N_ATA);
    let amm = &rest[..n_amm];
    let wsol = &s_wsol[1];
    let ua = *user.address();
    if wsol.address() != &wsol_ata_of(&ua) { return Err(DefibError::BadPda.into()); }
    ata_roles(s_wsol, &ua, wsol.address(), &WSOL)?;
    ata_roles(s_base, &ua, base_ata.address(), mint)?;
    roles(amm, &ua, mint, base_ata.address(), wsol.address())?;
    let seeds: Vec<Seed> = user_seeds.iter().map(|s| Seed::from(*s)).collect();
    cpi_slice(&ATA_PROGRAM, &[1], s_wsol, &ua, &seeds)?;
    sys::transfer_signed(user, wsol, amt, user_seeds)?;
    let metas = [InstructionAccount::writable(wsol.address())];
    invoke_signed(&InstructionView { program_id: &SPL_TOKEN, data: &[17], accounts: &metas }, &[wsol], &[])?; // SyncNative
    cpi_slice(&ATA_PROGRAM, &[1], s_base, &ua, &seeds)?;
    let mut d = [0u8; 25];
    d[..8].copy_from_slice(&D_AMM_BUY_EXACT_QUOTE_IN);
    d[8..16].copy_from_slice(&amt.to_le_bytes());
    d[16..24].copy_from_slice(&min_out.to_le_bytes());
    d[24] = 0; // track_volume = Some(false)
    cpi_slice(&PUMP_AMM, &d, amm, &ua, &seeds)?;
    close_wsol(wsol, user, &seeds)
}

/// Sell `q` base for SOL on the pool. segs: wsol ATA create (6) | amm sell (n).
pub fn sell(user: &AccountView, user_seeds: &[&[u8]], base_ata: &AccountView, mint: &Address, segs: &[AccountView], n_amm: usize,
            q: u64, min_out: u64) -> ProgramResult {
    let (s_wsol, rest) = segs.split_at(N_ATA);
    let amm = &rest[..n_amm];
    let wsol = &s_wsol[1];
    let ua = *user.address();
    if wsol.address() != &wsol_ata_of(&ua) { return Err(DefibError::BadPda.into()); }
    ata_roles(s_wsol, &ua, wsol.address(), &WSOL)?;
    roles(amm, &ua, mint, base_ata.address(), wsol.address())?;
    let seeds: Vec<Seed> = user_seeds.iter().map(|s| Seed::from(*s)).collect();
    cpi_slice(&ATA_PROGRAM, &[1], s_wsol, &ua, &seeds)?;
    let mut d = [0u8; 24];
    d[..8].copy_from_slice(&D_AMM_SELL);
    d[8..16].copy_from_slice(&q.to_le_bytes());
    d[16..24].copy_from_slice(&min_out.to_le_bytes());
    cpi_slice(&PUMP_AMM, &d, amm, &ua, &seeds)?;
    close_wsol(wsol, user, &seeds)
}

// ---- pools quoted in a token (the buyback token) instead of SOL: no wrapping, the user's quote ATA is the capital ----

/// amm buy/sell roles for a token-quoted pool: user, base/quote mints, the user's base/quote ATAs, the program, token programs.
fn quoted_roles(amm: &[AccountView], user: &Address, mint: &Address, quote: &Address, base_ata: &Address, quote_ata: &Address) -> ProgramResult {
    let ok = amm[1].address() == user && amm[3].address() == mint && amm[4].address() == quote && amm[5].address() == base_ata
        && amm[6].address() == quote_ata && amm[16].address() == &PUMP_AMM && is_token_program(amm[11].address()) && is_token_program(amm[12].address());
    if ok { Ok(()) } else { Err(DefibError::BadPda.into()) }
}

/// The user's quote ATA named by an amm segment (index 6), checked to be the canonical ATA for (user, quote token program, quote).
pub fn quoted_ata<'a>(amm: &'a [AccountView], user: &Address, quote: &Address) -> Result<&'a AccountView, ProgramError> {
    if amm.len() < 17 { return Err(ProgramError::NotEnoughAccountKeys); }
    let qprog = amm[12].address();
    if !is_token_program(qprog) { return Err(DefibError::BadProgram.into()); }
    let (want, _) = Address::find_program_address(&[user.as_ref(), qprog.as_ref(), quote.as_ref()], &ATA_PROGRAM);
    if amm[6].address() != &want { return Err(DefibError::BadPda.into()); }
    Ok(&amm[6])
}

/// Spend `amt` of the quote token for base on a token-quoted pool. segs: base ATA create (6) | amm buy (n).
pub fn buy_quoted(user: &AccountView, user_seeds: &[&[u8]], base_ata: &AccountView, mint: &Address, quote: &Address, segs: &[AccountView],
                  n_amm: usize, amt: u64, min_out: u64) -> ProgramResult {
    let (s_base, rest) = segs.split_at(N_ATA);
    let amm = &rest[..n_amm];
    let ua = *user.address();
    let qa = quoted_ata(amm, &ua, quote)?;
    ata_roles(s_base, &ua, base_ata.address(), mint)?;
    quoted_roles(amm, &ua, mint, quote, base_ata.address(), qa.address())?;
    let seeds: Vec<Seed> = user_seeds.iter().map(|s| Seed::from(*s)).collect();
    cpi_slice(&ATA_PROGRAM, &[1], s_base, &ua, &seeds)?;
    let mut d = [0u8; 25];
    d[..8].copy_from_slice(&D_AMM_BUY_EXACT_QUOTE_IN);
    d[8..16].copy_from_slice(&amt.to_le_bytes());
    d[16..24].copy_from_slice(&min_out.to_le_bytes());
    d[24] = 0; // track_volume = Some(false)
    cpi_slice(&PUMP_AMM, &d, amm, &ua, &seeds)
}

/// Sell `q` base for the quote token on a token-quoted pool. segs: amm sell (n).
pub fn sell_quoted(user: &AccountView, user_seeds: &[&[u8]], base_ata: &AccountView, mint: &Address, quote: &Address, segs: &[AccountView],
                   n_amm: usize, q: u64, min_out: u64) -> ProgramResult {
    let amm = &segs[..n_amm];
    let ua = *user.address();
    let qa = quoted_ata(amm, &ua, quote)?;
    quoted_roles(amm, &ua, mint, quote, base_ata.address(), qa.address())?;
    let seeds: Vec<Seed> = user_seeds.iter().map(|s| Seed::from(*s)).collect();
    let mut d = [0u8; 24];
    d[..8].copy_from_slice(&D_AMM_SELL);
    d[8..16].copy_from_slice(&q.to_le_bytes());
    d[16..24].copy_from_slice(&min_out.to_le_bytes());
    cpi_slice(&PUMP_AMM, &d, amm, &ua, &seeds)
}
