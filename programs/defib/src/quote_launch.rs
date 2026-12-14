//! Rebirth quoted in the buyback token (feature QUOTE_LAUNCH, off by default). Same Rebirth state machine,
//! same 80/20 fee lock, same "escrow → pump / heart only" rule as `discharge_launch`; two steps:
//!   discharge_quote_buy:     Begun → QuoteReady. Escrow buys the buyback token with its SOL (curve or PumpSwap,
//!                            price read on-chain, slippage-guarded), keeping a SOL reserve for the launch rents.
//!   discharge_launch_quoted: QuoteReady → Launched, atomically: pump.create_v2 with quote = buyback token
//!                            (creator = escrow) → escrow's token account for the new coin → fee sharing locked to
//!                            [heart 80% / burn 20%] → first buy (pump buy_exact_quote_in_v2, tokens for the airdrop)
//!                            → all remaining buyback tokens to the heart's token account, remaining SOL above the
//!                            airdrop reserve to the heart vault.
//! Solana caps a transaction at 64 (cross-)program invocations; a quoted create + first buy alone use ~35, so the
//! buyback-token accounts that can exist before the coin does (creator vault's, heart's, burn vault's, the fee
//! recipients', the escrow's volume accumulator's) are created beforehand by the crank (idempotent, permissionless).
//! The program checks the addresses it relies on; pump checks the rest.
//! While QUOTE_LAUNCH is on, the SOL `discharge_launch` is refused, so a discharge can't be raced into the other path.
use crate::{error::DefibError, heart::{cpi_slice, token_balance}, launch::*, state::*, sys, *};
use pinocchio::cpi::{Seed, Signer};

const D_UPDATE_SHARES_V2: [u8; 8] = [111, 251, 49, 6, 78, 78, 106, 18];
const D_BUY_EXACT_QUOTE_IN_V2: [u8; 8] = [194, 171, 28, 70, 104, 77, 91, 47];
/// SOL the escrow keeps through the swap for everything the quoted launch creates (mint, curve and its token
/// accounts, fee-sharing config, 4 token accounts, heart state, buyer accounts). Whatever is left after the launch
/// goes to the heart vault, so nothing is lost.
pub const LAUNCH_SOL_RESERVE: u64 = 20_000_000;
const AIRDROP_SLOTS: u64 = 20;
const TOKEN22_ACCOUNT_LEN: usize = 170;
const N_ATA: usize = 6;
const N_SHARING: usize = 13;
const N_SHARES_V2: usize = 21;
const N_BUY_V2: usize = 27;

fn airdrop_reserve(rent: &Rent) -> Result<u64, ProgramError> {
    Ok(rent.try_minimum_balance(0)? + rent.try_minimum_balance(TOKEN22_ACCOUNT_LEN)? * AIRDROP_SLOTS)
}

fn quote_launch_on(cfg: &Config, defib_mint: &AccountView) -> ProgramResult {
    if cfg.paused { return Err(DefibError::Paused.into()); }
    if cfg.features & FEATURE_QUOTE_LAUNCH == 0 || !cfg.defib_mint_set { return Err(DefibError::WrongStage.into()); }
    if defib_mint.address() != &cfg.defib_mint { return Err(DefibError::BadAccountData.into()); }
    Ok(())
}

/// accounts: [payer (s,w), config, rebirth (w), escrow (w), defib_mint (w), escrow_defib_ata (w), bonding_curve | canonical pool,
///   system, token program of defib_mint] + mode 1: ATA create (6) + pump buy (18) | mode 3: WSOL ATA (6) + base ATA (6) + pump_amm buy (n)
/// data: mode u8, [n u8 for mode 3]
pub fn discharge_quote_buy(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let mode = *data.first().ok_or(ProgramError::InvalidInstructionData)?;
    let n_amm = data.get(1).copied().unwrap_or(0) as usize;
    let need = 9 + match mode {
        1 => N_ATA + 18,
        3 if n_amm >= 17 => 2 * crate::amm::N_ATA + n_amm,
        _ => return Err(ProgramError::InvalidInstructionData),
    };
    if accounts.len() < need { return Err(ProgramError::NotEnoughAccountKeys); }
    let (fixed, segs) = accounts.split_at_mut(9);
    let [_payer, config, rebirth, escrow, dmint, eata, curve, _system, token] = fixed else { return Err(ProgramError::NotEnoughAccountKeys) };
    let cfg = load_config(program_id, config)?;
    quote_launch_on(&cfg, dmint)?;
    if !rebirth.owned_by(program_id) { return Err(DefibError::BadOwner.into()); }
    let mut rb = Rebirth::load(&rebirth.try_borrow()?)?;
    if rb.stage != Stage::Begun as u8 { return Err(DefibError::WrongStage.into()); }
    let n_le = rb.n.to_le_bytes();
    expect_pda(rebirth, &[SEED_REBIRTH, &n_le], rb.bump, program_id)?;
    expect_pda(escrow, &[SEED_ESCROW, &n_le], rb.escrow_bump, program_id)?;
    let rent = Rent::get()?;
    let keep = airdrop_reserve(&rent)? + LAUNCH_SOL_RESERVE + rent.try_minimum_balance(TOKEN22_ACCOUNT_LEN)? + TRADE_BUFFER;
    let amt = escrow.lamports().saturating_sub(keep);
    if amt < crate::burn::MIN_BURN_BUY { return Err(DefibError::BelowThreshold.into()); }
    let eb = [rb.escrow_bump];
    crate::burn::buy_defib(escrow, &[SEED_ESCROW, &n_le, &eb], dmint, eata, curve, token, segs, mode, n_amm, amt)?;
    rb.stage = Stage::QuoteReady as u8;
    rb.store(&mut rebirth.try_borrow_mut()?)
}

/// accounts (fixed): [payer (s,w), config, rebirth (w), escrow (w), mint (s,w), heart_vault (w), heart_state (w), burn_vault,
///   system, defib_mint, escrow_defib_ata (w), heart_defib_ata (w), token program of defib_mint, ATA program]
/// then segments: create_v2 (n_create ≥ 21: 16 + quote accounts) | escrow base ATA create (6) | create_fee_sharing_config (13)
///   | update_fee_shares_v2 (21) | buy_exact_quote_in_v2 (27)
/// data: min_tokens_out u64, n_create u8
pub fn discharge_launch_quoted(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let mut r = Reader::new(data);
    let min_tokens_out = r.u64()?;
    let n_create = r.u8()? as usize;
    if n_create < 21 { return Err(ProgramError::InvalidInstructionData); }
    const NF: usize = 14;
    if accounts.len() < NF + n_create + N_ATA + N_SHARING + N_SHARES_V2 + N_BUY_V2 { return Err(ProgramError::NotEnoughAccountKeys); }
    let (fixed, segs) = accounts.split_at_mut(NF);
    let [_payer, config, rebirth, escrow, mint, heart_vault, heart_state, burn_vault, _system, dmint, eata, hqata, qtoken, _ata_prog] = fixed else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let (s_create, rest) = segs.split_at(n_create);
    let (s_ata, rest) = rest.split_at(N_ATA);
    let (s_sharing, rest) = rest.split_at(N_SHARING);
    let (s_shares, rest) = rest.split_at(N_SHARES_V2);
    let s_buy = &rest[..N_BUY_V2];

    let cfg = load_config(program_id, config)?;
    quote_launch_on(&cfg, dmint)?;
    if !rebirth.owned_by(program_id) { return Err(DefibError::BadOwner.into()); }
    let mut rb = Rebirth::load(&rebirth.try_borrow()?)?;
    if rb.stage != Stage::QuoteReady as u8 { return Err(DefibError::WrongStage.into()); }
    let n_le = rb.n.to_le_bytes();
    expect_pda(rebirth, &[SEED_REBIRTH, &n_le], rb.bump, program_id)?;
    expect_pda(escrow, &[SEED_ESCROW, &n_le], rb.escrow_bump, program_id)?;
    expect_pda(burn_vault, &[SEED_BURN], cfg.burn_bump, program_id)?;
    require_signer(mint)?;
    let (hv, _) = find_pda(&[SEED_HEART, mint.address().as_ref()], program_id);
    let (hs, hs_bump) = find_pda(&[SEED_HEART_STATE, mint.address().as_ref()], program_id);
    if heart_vault.address() != &hv || heart_state.address() != &hs { return Err(DefibError::BadPda.into()); }
    if !crate::amm::is_token_program(qtoken.address()) || !dmint.owned_by(qtoken.address()) { return Err(DefibError::BadProgram.into()); }
    let ata_of = |owner: &Address, tp: &Address, m: &Address| Address::find_program_address(&[owner.as_ref(), tp.as_ref(), m.as_ref()], &ATA_PROGRAM).0;
    let escrow_addr = *escrow.address();
    if eata.address() != &ata_of(&escrow_addr, qtoken.address(), dmint.address())
        || hqata.address() != &ata_of(&hv, qtoken.address(), dmint.address()) { return Err(DefibError::BadPda.into()); }

    // segment roles: CPI targets, the escrow as the only signer we lend, owners/mints of every account it pays for
    let at = |seg: &[AccountView], i: usize| seg.get(i).map(|a| *a.address());
    let escrow_base_ata = ata_of(&escrow_addr, &TOKEN_2022, mint.address());
    let ata_ok = at(s_ata, 0) == Some(escrow_addr) && at(s_ata, 1) == Some(escrow_base_ata) && at(s_ata, 2) == Some(escrow_addr)
        && at(s_ata, 3) == Some(*mint.address()) && at(s_ata, 5) == Some(TOKEN_2022);
    if !ata_ok { return Err(DefibError::BadPda.into()); }
    // heart capital goes only to the heart's own buyback-token account (pre-created, owned by the token program)
    if !hqata.owned_by(qtoken.address()) { return Err(DefibError::BadOwner.into()); }
    let roles_ok = at(s_create, 0) == Some(*mint.address()) && at(s_create, 5) == Some(escrow_addr) && at(s_create, 15) == Some(PUMP)
        && at(s_create, 16) == Some(*dmint.address())
        && at(s_sharing, 1) == Some(PUMP_FEES) && at(s_sharing, 2) == Some(escrow_addr) && at(s_sharing, 4) == Some(*mint.address())
        && at(s_shares, 1) == Some(PUMP_FEES) && at(s_shares, 2) == Some(escrow_addr) && at(s_shares, 4) == Some(*mint.address());
    if !roles_ok { return Err(DefibError::BadPda.into()); }
    crate::heart::quote_roles(s_buy, mint.address(), dmint.address(), &escrow_addr, &escrow_base_ata, s_create[2].address(), 26)?;

    let eb = [rb.escrow_bump];
    let seeds = [Seed::from(SEED_ESCROW), Seed::from(&n_le), Seed::from(&eb)];
    let es: &[&[u8]] = &[SEED_ESCROW, &n_le, &eb];

    // 1. create_v2 quoted in the buyback token (creator = escrow; creator fee rate from params — pump honours it here)
    let mut d = Vec::with_capacity(320);
    d.extend_from_slice(&[214, 144, 76, 236, 95, 139, 49, 180]);
    for s in [&rb.name[..rb.name_len as usize], &rb.symbol[..rb.symbol_len as usize], &rb.uri[..rb.uri_len as usize]] {
        d.extend_from_slice(&(s.len() as u32).to_le_bytes());
        d.extend_from_slice(s);
    }
    d.extend_from_slice(escrow_addr.as_ref());
    d.push(0); // is_mayhem_mode = false
    d.push(0); // is_cashback_enabled = Some(false)
    d.extend_from_slice(&(cfg.params.creator_fee_bps as u64).to_le_bytes());
    d.push(0); // is_holder_reward = false
    cpi_slice(&PUMP, &d, s_create, &escrow_addr, &seeds)?;
    let curve = &s_create[2];
    let (curve_addr, _) = Address::find_program_address(&[b"bonding-curve", mint.address().as_ref()], &PUMP);
    if curve.address() != &curve_addr || !curve.owned_by(&PUMP) { return Err(DefibError::BadPda.into()); }
    {
        let c = curve.try_borrow()?;
        if c.get(49..81) != Some(escrow_addr.as_ref()) || c.get(83..115) != Some(dmint.address().as_ref()) {
            return Err(DefibError::BadAccountData.into());
        }
    }

    // 2. heart vault rent-exempt before shares point at it; escrow's account for the airdrop tokens
    let rent = Rent::get()?;
    let base = rent.try_minimum_balance(0)?;
    if heart_vault.lamports() < base { sys::transfer_signed(escrow, heart_vault, base - heart_vault.lamports(), es)?; }
    cpi_slice(&ATA_PROGRAM, &[1], s_ata, &escrow_addr, &seeds)?;

    // 3. fee sharing → lock [heart 80 / burn 20]
    cpi_slice(&PUMP_FEES, &[195, 78, 86, 76, 111, 52, 251, 213], s_sharing, &escrow_addr, &seeds)?;
    let mut d = Vec::with_capacity(8 + 4 + 2 * 34);
    d.extend_from_slice(&D_UPDATE_SHARES_V2);
    d.extend_from_slice(&2u32.to_le_bytes());
    d.extend_from_slice(hv.as_ref()); d.extend_from_slice(&HEART_HEART_BPS.to_le_bytes());
    d.extend_from_slice(burn_vault.address().as_ref()); d.extend_from_slice(&HEART_BURN_BPS.to_le_bytes());
    cpi_slice(&PUMP_FEES, &d, s_shares, &escrow_addr, &seeds)?;
    verify_locked(&s_sharing[5], mint.address(), &hv, burn_vault.address())?;

    // 4. first buy with the buyback token (airdrop tokens land in the escrow's base ATA)
    let held = token_balance(eata);
    let spend = (held as u128 * (10_000 - cfg.params.heart_capital_bps) as u128 / 10_000) as u64;
    if spend == 0 { return Err(DefibError::BelowThreshold.into()); }
    let mut d = [0u8; 25];
    d[..8].copy_from_slice(&D_BUY_EXACT_QUOTE_IN_V2);
    d[8..16].copy_from_slice(&spend.to_le_bytes());
    d[16..24].copy_from_slice(&min_tokens_out.max(1).to_le_bytes());
    d[24] = 0; // partial_fill = Some(false)
    cpi_slice(&PUMP, &d, s_buy, &escrow_addr, &seeds)?;

    // 5. heart capital: every remaining buyback token → heart token account; SOL above the airdrop reserve → heart vault
    let capital = token_balance(eata);
    if capital > 0 {
        let decimals = *dmint.try_borrow()?.get(44).ok_or(DefibError::BadAccountData)?;
        let mut d = [0u8; 10];
        d[0] = 12; // TransferChecked
        d[1..9].copy_from_slice(&capital.to_le_bytes());
        d[9] = decimals;
        let metas = [InstructionAccount::writable(eata.address()), InstructionAccount::readonly(dmint.address()),
            InstructionAccount::writable(hqata.address()), InstructionAccount::readonly_signer(&escrow_addr)];
        let ix = InstructionView { program_id: qtoken.address(), data: &d, accounts: &metas };
        invoke_signed(&ix, &[&*eata, &*dmint, &*hqata, &*escrow], &[Signer::from(&seeds)])?;
    }
    let hsb = [hs_bump];
    let hs_seeds = [Seed::from(SEED_HEART_STATE), Seed::from(mint.address().as_ref()), Seed::from(&hsb)];
    sys::create_account_signed(escrow, heart_state, rent.try_minimum_balance(HEART_STATE_LEN)?, HEART_STATE_LEN as u64,
        program_id, &[Signer::from(&seeds), Signer::from(&hs_seeds)])?;
    let sol_left = escrow.lamports().saturating_sub(airdrop_reserve(&rent)?);
    if sol_left > 0 { sys::transfer_signed(escrow, heart_vault, sol_left, es)?; }
    {
        let mut h = heart_state.try_borrow_mut()?;
        h[0] = HEART_STATE_DISC;
        h[1] = CONFIG_VERSION;
        h[2] = hs_bump;
        h[3..35].copy_from_slice(mint.address().as_ref());
        h[35..43].copy_from_slice(&capital.to_le_bytes()); // initial capital (buyback-token units)
    }
    rb.new_mint = *mint.address();
    rb.stage = Stage::Launched as u8;
    rb.store(&mut rebirth.try_borrow_mut()?)
}

use pinocchio::{cpi::invoke_signed, instruction::{InstructionAccount, InstructionView}};
