//! heart_tick — permissionless. The program alone decides what the heart does on the bonding curve:
//!   DIP_BUY       price < ref·(1−d): buy back toward ref (≤ buy_frac of the vault), burn burn_bps of it
//!   STRENGTH_SELL price > ref·(1+u): sell sell_frac of the heart's tokens
//!   QUIET         no price move for quiet_secs: small trade toward a 50/50 SOL/token value balance
//!   (nothing)     only observation state is updated
//! The crank passes the account segment for the mode it expects (1 = buy, 2 = sell); if the program's
//! decision differs it fails with HeartModeMismatch and the crank retries with the other segment.
//! Every trade logs `heart:<REASON>:<sol>:<tokens>:<burned>` for the indexer.
use crate::{error::DefibError, launch::*, sys, *};
use pinocchio::{
    cpi::{invoke_signed, invoke_signed_with_slice, Seed, Signer},
    instruction::{InstructionAccount, InstructionView},
};

const D_SELL: [u8; 8] = [51, 230, 133, 164, 1, 127, 131, 173];
const D_BUY_EXACT_SOL_IN: [u8; 8] = [56, 252, 116, 8, 158, 223, 205, 95];
const D_BUY_EXACT_QUOTE_IN_V2: [u8; 8] = [194, 171, 28, 70, 104, 77, 91, 47];
const D_SELL_V2: [u8; 8] = [93, 246, 130, 60, 231, 233, 64, 178];
const PQ: u128 = 1_000_000_000_000; // price scale: lamports·1e12 / raw token
const MIN_TRADE: u64 = 1_000_000; // 0.001 SOL
const SLIPPAGE_BPS: u128 = 200;
const CURVE_FEE_BPS: u128 = 125;
const N_FIXED: usize = 9;
const N_HEART_ATA: usize = 6;
const N_HEART_BUY: usize = 18;
const N_HEART_SELL: usize = 16;

// heart_state layout (HEART_STATE_LEN = 160)
const O_CAPITAL: usize = 35;
const O_REF: usize = 43;
const O_LAST_PRICE: usize = 59;
const O_LAST_TRADE_SLOT: usize = 75;
const O_LAST_MOVE_TS: usize = 83;
const O_BUYS: usize = 91;
const O_SELLS: usize = 99;
const O_QUIET: usize = 107;
const O_BURNED: usize = 115;
const O_VOLUME: usize = 123;
const O_COMP: usize = 131;
const O_LAST_OBS_SLOT: usize = 139;

fn rd64(d: &[u8], o: usize) -> u64 { u64::from_le_bytes(d[o..o + 8].try_into().unwrap()) }
fn rd128(d: &[u8], o: usize) -> u128 { u128::from_le_bytes(d[o..o + 16].try_into().unwrap()) }
fn wr64(d: &mut [u8], o: usize, v: u64) { d[o..o + 8].copy_from_slice(&v.to_le_bytes()) }
fn wr128(d: &mut [u8], o: usize, v: u128) { d[o..o + 16].copy_from_slice(&v.to_le_bytes()) }

pub fn isqrt(n: u128) -> u128 {
    if n < 2 { return n; }
    let mut x = 1u128 << ((128 - n.leading_zeros()).div_ceil(2));
    loop {
        let y = (x + n / x) / 2;
        if y >= x { return x; }
        x = y;
    }
}

pub(crate) fn token_balance(acc: &AccountView) -> u64 {
    acc.try_borrow().ok().and_then(|d| d.get(64..72).map(|b| u64::from_le_bytes(b.try_into().unwrap()))).unwrap_or(0)
}

pub(crate) fn log(msg: &str) {
    #[cfg(any(target_os = "solana", target_arch = "bpf"))]
    unsafe { pinocchio::syscalls::sol_log_(msg.as_ptr(), msg.len() as u64) };
    #[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
    let _ = msg;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act { None, Buy(u64, &'static str), Sell(u64, &'static str) }

/// accounts: [payer (s,w), config, heart_state (w), heart_vault (w), mint (w), heart_ata (w), bonding_curve | canonical pool, system, token program of the mint]
///   mode 1 (buy):  + heart ATA create (6) + pump buy (18) + ATA program      mode 2 (sell): + pump sell (16)
///   mode 3 (PumpSwap buy): + WSOL ATA create (6) + base ATA create (6) + pump_amm buy (n)   mode 4 (PumpSwap sell): + WSOL ATA create (6) + pump_amm sell (n)
///   mode 5 (quoted curve buy): + heart ATA create (6) + pump buy_v2 (n) + ATA program   mode 6 (quoted curve sell): + pump sell_v2 (n)
///   mode 7 (quoted PumpSwap buy): + base ATA create (6) + pump_amm buy (n) + ATA program   mode 8 (quoted PumpSwap sell): + pump_amm sell (n)
///   (modes 5–8 need feature QUOTE_ASSETS; 7/8 trade the coin/buyback-token canonical pool after migrate_v2, no SOL wrapping)
/// data: mode u8, [n u8 for modes 3–8]
pub fn heart_tick(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let mode = *data.first().ok_or(ProgramError::InvalidInstructionData)?;
    let n_amm = data.get(1).copied().unwrap_or(0) as usize;
    // modes 7/8 (feature QUOTE_ASSETS): a curve quoted in the buyback token migrated to its coin/buyback-token PumpSwap pool
    let qamm_mode = mode == 7 || mode == 8;
    let amm_mode = mode == 3 || mode == 4 || qamm_mode;
    // modes 5/6 (feature QUOTE_ASSETS): curve quoted in the buyback token instead of SOL (pump buy/sell v2)
    let quote_mode = mode == 5 || mode == 6;
    let quoted = quote_mode || qamm_mode;
    if quote_mode && n_amm < if mode == 5 { 27 } else { 26 } { return Err(ProgramError::InvalidInstructionData); }
    if amm_mode && n_amm < 17 { return Err(ProgramError::InvalidInstructionData); }
    let amm_off = match mode { 3 => 2 * crate::amm::N_ATA, 4 | 7 => crate::amm::N_ATA, _ => 0 };
    let need = N_FIXED + match mode {
        1 => N_HEART_ATA + N_HEART_BUY + 1,
        2 => N_HEART_SELL,
        3 | 4 => amm_off + n_amm,
        5 => N_HEART_ATA + n_amm + 1,
        6 | 8 => n_amm,
        7 => crate::amm::N_ATA + n_amm + 1,
        _ => return Err(ProgramError::InvalidInstructionData),
    };
    if accounts.len() < need { return Err(ProgramError::NotEnoughAccountKeys); }
    let (fixed, segs) = accounts.split_at_mut(N_FIXED);
    let [payer, config, hstate, vault, mint, hata, curve, _system, token] = fixed else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let cfg = load_config(program_id, config)?;
    if cfg.paused { return Err(DefibError::Paused.into()); }
    if quoted && (cfg.features & FEATURE_QUOTE_ASSETS == 0 || !cfg.defib_mint_set) { return Err(DefibError::WrongStage.into()); }
    let p = cfg.params;
    if !hstate.owned_by(program_id) { return Err(DefibError::BadOwner.into()); }
    let (hs_addr, _) = find_pda(&[SEED_HEART_STATE, mint.address().as_ref()], program_id);
    let (hv_addr, hv_bump) = find_pda(&[SEED_HEART, mint.address().as_ref()], program_id);
    if hstate.address() != &hs_addr || vault.address() != &hv_addr { return Err(DefibError::BadPda.into()); }
    if hstate.try_borrow()?.first() != Some(&HEART_STATE_DISC) { return Err(DefibError::BadAccountData.into()); }
    if !crate::amm::is_token_program(token.address()) || !mint.owned_by(token.address()) { return Err(DefibError::BadProgram.into()); }
    if qamm_mode {
        crate::amm::check_pool_quoted(curve, mint.address(), &cfg.defib_mint)?; // canonical coin/buyback-token pool
    } else if amm_mode {
        crate::amm::check_pool(curve, mint.address())?; // `curve` slot holds the canonical PumpSwap pool here
    } else {
        let (curve_addr, _) = Address::find_program_address(&[b"bonding-curve", mint.address().as_ref()], &PUMP);
        if curve.address() != &curve_addr || !curve.owned_by(&PUMP) { return Err(DefibError::BadPda.into()); }
        if quote_mode && curve.try_borrow()?.get(83..115) != Some(cfg.defib_mint.as_ref()) { return Err(DefibError::BadAccountData.into()); }
    }
    let (want_ata, _) = Address::find_program_address(&[hv_addr.as_ref(), token.address().as_ref(), mint.address().as_ref()], &ATA_PROGRAM);
    if hata.address() != &want_ata { return Err(DefibError::BadPda.into()); }

    let reserves = |c: &AccountView| -> Result<(u128, u128, bool), ProgramError> {
        let d = c.try_borrow()?;
        if d.len() < 49 { return Err(DefibError::BadAccountData.into()); }
        Ok((rd64(&d, 8) as u128, rd64(&d, 16) as u128, d[48] != 0))
    };
    let market = |curve: &AccountView, segs: &[AccountView]| -> Result<(u128, u128), ProgramError> {
        if amm_mode { return crate::amm::reserves(curve, &segs[amm_off..amm_off + n_amm]); }
        let (t, q, complete) = reserves(curve)?;
        if complete { return Err(DefibError::WrongStage.into()); } // migrated → modes 3/4 (SOL pool) or 7/8 (quoted pool)
        Ok((t, q))
    };
    let (vtok, vsol) = market(curve, segs)?;
    if vtok == 0 || vsol == 0 { return Err(DefibError::BadAccountData.into()); }
    let price = vsol * PQ / vtok;

    let clock = Clock::get()?;
    let (now, slot) = (clock.unix_timestamp, clock.slot);
    let (mut refp, last_price, last_trade_slot, mut last_move_ts, last_obs_slot) = {
        let d = hstate.try_borrow()?;
        (rd128(&d, O_REF), rd128(&d, O_LAST_PRICE), rd64(&d, O_LAST_TRADE_SLOT), rd64(&d, O_LAST_MOVE_TS) as i64, rd64(&d, O_LAST_OBS_SLOT))
    };
    if refp == 0 { refp = price; last_move_ts = now; }
    if last_price > 0 && price.abs_diff(last_price) * 1_000 > last_price { last_move_ts = now; }

    let rent = Rent::get()?;
    // vault base + its ATA + buffer for accounts pump creates for a new buyer (≈0.00095 SOL)
    let keep = rent.try_minimum_balance(0)? + rent.try_minimum_balance(170)? + crate::launch::TRADE_BUFFER;
    // quote mode: the heart's trading capital is its buyback-token balance (quote ATA), not SOL
    let qseg_off = if mode == 5 { N_HEART_ATA } else { 0 };
    let quote_ata: Option<&AccountView> = if qamm_mode {
        Some(crate::amm::quoted_ata(&segs[amm_off..amm_off + n_amm], &hv_addr, &cfg.defib_mint)?)
    } else if quote_mode { segs.get(qseg_off + 15) } else { None };
    if let (true, Some(qa)) = (quote_mode, quote_ata) {
        let qprog = segs[qseg_off + 4].address();
        if !crate::amm::is_token_program(qprog) { return Err(DefibError::BadProgram.into()); }
        let (want, _) = Address::find_program_address(&[hv_addr.as_ref(), qprog.as_ref(), cfg.defib_mint.as_ref()], &ATA_PROGRAM);
        if qa.address() != &want { return Err(DefibError::BadPda.into()); }
    }
    let avail = match quote_ata { Some(qa) => token_balance(qa), None => vault.lamports().saturating_sub(keep) };
    let tokens = token_balance(hata);
    let cooled = slot.saturating_sub(last_trade_slot) >= p.cooldown_slots as u64;

    let act = if !cooled {
        Act::None
    } else if price * 10_000 < refp * (10_000 - p.dip_bps as u128) {
        // SOL needed to push the curve back to ref: vsol·(sqrt(ref/price) − 1)
        let r = isqrt(refp * PQ / price.max(1) * PQ) ; // sqrt(ref/price)·1e12
        let needed = (vsol * r.saturating_sub(PQ) / PQ) as u64;
        let amt = (avail as u128 * p.buy_frac_bps as u128 / 10_000) as u64;
        let amt = amt.min(needed);
        if amt >= MIN_TRADE { Act::Buy(amt, "DIP_BUY") } else { Act::None }
    } else if price * 10_000 > refp * (10_000 + p.up_bps as u128) && tokens > 0 {
        Act::Sell((tokens as u128 * p.sell_frac_bps as u128 / 10_000) as u64, "STRENGTH_SELL")
    } else if now - last_move_ts > p.quiet_secs as i64 {
        // small young vaults still trade the minimum size in silence (heart alive from minute one)
        let budget = ((avail as u128 * p.quiet_frac_bps as u128 / 10_000) as u64).max(if avail >= 10 * MIN_TRADE { MIN_TRADE } else { 0 });
        let tok_value = (tokens as u128 * price / PQ) as u64;
        if budget < MIN_TRADE { Act::None }
        else if tok_value < avail { Act::Buy(budget, "QUIET") }
        else { Act::Sell(((budget as u128 * PQ / price.max(1)) as u64).min(tokens), "QUIET") }
    } else {
        Act::None
    };

    let vb = [hv_bump];
    let seeds = [Seed::from(SEED_HEART), Seed::from(mint.address().as_ref()), Seed::from(&vb)];
    let vault_addr = *vault.address();
    let (mut sol_moved, mut tok_moved, mut burned) = (0u64, 0u64, 0u64);
    let reason = match act {
        Act::None => "",
        Act::Buy(amt, why) => {
            if mode != 1 && mode != 3 && mode != 5 && mode != 7 { return Err(DefibError::HeartModeMismatch.into()); }
            let before = token_balance(hata);
            let net = amt as u128 * (10_000 - CURVE_FEE_BPS) / 10_000;
            let expected = vtok - vsol * vtok / (vsol + net);
            let min_out = (expected * (10_000 - SLIPPAGE_BPS) / 10_000).max(1) as u64;
            if mode == 7 {
                crate::amm::buy_quoted(vault, &[SEED_HEART, mint.address().as_ref(), &vb], hata, mint.address(), &cfg.defib_mint, segs, n_amm, amt, min_out)?;
            } else if mode == 3 {
                crate::amm::buy(vault, &[SEED_HEART, mint.address().as_ref(), &vb], hata, mint.address(), segs, n_amm, amt, min_out)?;
            } else if mode == 5 {
                let (s_ata, rest) = segs.split_at(N_HEART_ATA);
                let s_buy = &rest[..n_amm];
                quote_roles(s_buy, mint.address(), &cfg.defib_mint, &vault_addr, hata.address(), curve.address(), 26)?;
                let same = |a: &AccountView, b: &Address| a.address() == b;
                if !same(&s_ata[0], &vault_addr) || !same(&s_ata[1], hata.address()) || !same(&s_ata[2], &vault_addr) || !same(&s_ata[3], mint.address()) {
                    return Err(DefibError::BadPda.into());
                }
                cpi_slice(&ATA_PROGRAM, &[1], s_ata, &vault_addr, &seeds)?;
                let mut d = [0u8; 25];
                d[..8].copy_from_slice(&D_BUY_EXACT_QUOTE_IN_V2);
                d[8..16].copy_from_slice(&amt.to_le_bytes());
                d[16..24].copy_from_slice(&min_out.to_le_bytes());
                d[24] = 0; // partial_fill = Some(false)
                cpi_slice(&PUMP, &d, s_buy, &vault_addr, &seeds)?;
            } else {
            let (s_ata, rest) = segs.split_at(N_HEART_ATA);
            let s_buy = &rest[..N_HEART_BUY];
            let same = |a: &AccountView, b: &Address| a.address() == b;
            if !same(&s_ata[0], &vault_addr) || !same(&s_ata[1], hata.address()) || !same(&s_ata[2], &vault_addr) || !same(&s_ata[3], mint.address())
                || !same(&s_buy[2], mint.address()) || !same(&s_buy[5], hata.address()) || !same(&s_buy[6], &vault_addr) || !same(&s_buy[11], &PUMP)
            { return Err(DefibError::BadPda.into()); }
            cpi_slice(&ATA_PROGRAM, &[1], s_ata, &vault_addr, &seeds)?;
            let mut d = [0u8; 26];
            d[..8].copy_from_slice(&D_BUY_EXACT_SOL_IN);
            d[8..16].copy_from_slice(&amt.to_le_bytes());
            d[16..24].copy_from_slice(&min_out.to_le_bytes());
            cpi_slice(&PUMP, &d, s_buy, &vault_addr, &seeds)?;
            }
            let bought = token_balance(hata).saturating_sub(before);
            sol_moved = amt; tok_moved = bought;
            if why == "DIP_BUY" {
                burned = (bought as u128 * p.burn_bps as u128 / 10_000) as u64;
                if burned > 0 {
                    let mut d = [0u8; 10];
                    d[0] = 15; // BurnChecked
                    d[1..9].copy_from_slice(&burned.to_le_bytes());
                    d[9] = 6;
                    let metas = [InstructionAccount::writable(hata.address()), InstructionAccount::writable(mint.address()), InstructionAccount::readonly_signer(&vault_addr)];
                    let ix = InstructionView { program_id: token.address(), data: &d, accounts: &metas };
                    invoke_signed(&ix, &[&*hata, &*mint, &*vault], &[Signer::from(&seeds)])?;
                }
            }
            why
        }
        Act::Sell(q, why) => {
            if mode != 2 && mode != 4 && mode != 6 && mode != 8 { return Err(DefibError::HeartModeMismatch.into()); }
            if q == 0 { return Err(DefibError::BelowThreshold.into()); }
            let before = match quote_ata { Some(qa) => token_balance(qa), None => vault.lamports() };
            let gross = vsol - vsol * vtok / (vtok + q as u128);
            let min_sol = (gross * (10_000 - CURVE_FEE_BPS - SLIPPAGE_BPS) / 10_000) as u64;
            if mode == 8 {
                crate::amm::sell_quoted(vault, &[SEED_HEART, mint.address().as_ref(), &vb], hata, mint.address(), &cfg.defib_mint, segs, n_amm, q, min_sol)?;
            } else if mode == 4 {
                crate::amm::sell(vault, &[SEED_HEART, mint.address().as_ref(), &vb], hata, mint.address(), segs, n_amm, q, min_sol)?;
            } else if mode == 6 {
                let s_sell = &segs[..n_amm];
                quote_roles(s_sell, mint.address(), &cfg.defib_mint, &vault_addr, hata.address(), curve.address(), 25)?;
                let mut d = [0u8; 24];
                d[..8].copy_from_slice(&D_SELL_V2);
                d[8..16].copy_from_slice(&q.to_le_bytes());
                d[16..24].copy_from_slice(&min_sol.to_le_bytes());
                cpi_slice(&PUMP, &d, s_sell, &vault_addr, &seeds)?;
            } else {
            let s_sell = &segs[..N_HEART_SELL];
            let same = |a: &AccountView, b: &Address| a.address() == b;
            if !same(&s_sell[2], mint.address()) || !same(&s_sell[5], hata.address()) || !same(&s_sell[6], &vault_addr) || !same(&s_sell[11], &PUMP) {
                return Err(DefibError::BadPda.into());
            }
            let mut d = [0u8; 24];
            d[..8].copy_from_slice(&D_SELL);
            d[8..16].copy_from_slice(&q.to_le_bytes());
            d[16..24].copy_from_slice(&min_sol.to_le_bytes());
            cpi_slice(&PUMP, &d, s_sell, &vault_addr, &seeds)?;
            }
            sol_moved = match quote_ata { Some(qa) => token_balance(qa), None => vault.lamports() }.saturating_sub(before);
            tok_moved = q;
            why
        }
    };

    // crank gas compensation: only for a trade that actually happened
    let mut comp = 0u64;
    if !reason.is_empty() && p.crank_comp_lamports > 0 && payer.is_signer() {
        comp = (p.crank_comp_lamports as u64).min(vault.lamports().saturating_sub(keep));
        if comp > 0 { sys::transfer_signed(vault, payer, comp, &[SEED_HEART, mint.address().as_ref(), &vb])?; }
    }

    // observation + EMA reference (at most once per cooldown window, so tick spam can't drag ref)
    let (vtok2, vsol2) = market(curve, segs)?;
    let price_after = vsol2 * PQ / vtok2.max(1);
    let mut d = hstate.try_borrow_mut()?;
    if slot.saturating_sub(last_obs_slot) >= p.cooldown_slots as u64 || rd128(&d, O_REF) == 0 {
        let alpha = p.ref_alpha_bps as u128;
        refp = if price_after >= refp { refp + (price_after - refp) * alpha / 10_000 } else { refp - (refp - price_after) * alpha / 10_000 };
        wr64(&mut d, O_LAST_OBS_SLOT, slot);
    }
    wr128(&mut d, O_REF, refp);
    wr128(&mut d, O_LAST_PRICE, price_after);
    wr64(&mut d, O_LAST_MOVE_TS, last_move_ts as u64);
    if !reason.is_empty() {
        wr64(&mut d, O_LAST_TRADE_SLOT, slot);
        let ctr = match act { Act::Buy(_, "QUIET") | Act::Sell(_, "QUIET") => O_QUIET, Act::Buy(..) => O_BUYS, _ => O_SELLS };
        let c = rd64(&d, ctr) + 1; wr64(&mut d, ctr, c);
        let b = rd64(&d, O_BURNED) + burned; wr64(&mut d, O_BURNED, b);
        let v = rd64(&d, O_VOLUME) + sol_moved; wr64(&mut d, O_VOLUME, v);
        let cp = rd64(&d, O_COMP) + comp; wr64(&mut d, O_COMP, cp);
        let _ = O_CAPITAL;
        log(&format!("heart:{reason}:{sol_moved}:{tok_moved}:{burned}"));
    }
    Ok(())
}

pub(crate) fn cpi_slice(program: &Address, data: &[u8], accs: &[AccountView], signer: &Address, seeds: &[Seed]) -> ProgramResult {
    let metas: Vec<InstructionAccount> = accs.iter()
        .map(|a| InstructionAccount::new(a.address(), a.is_writable(), a.is_signer() || a.address() == signer))
        .collect();
    let ix = InstructionView { program_id: program, data, accounts: &metas };
    invoke_signed_with_slice(&ix, accs, &[Signer::from(seeds)])
}

#[cfg(test)]
mod tests {
    use super::isqrt;
    #[test]
    fn isqrt_exact() {
        for n in [0u128, 1, 2, 3, 4, 15, 16, 17, 1_000_000, u64::MAX as u128, (1u128 << 100) + 12345] {
            let r = isqrt(n);
            assert!(r * r <= n && (r + 1) * (r + 1) > n, "n={n} r={r}");
        }
    }
}

/// pump buy/sell v2 account roles we rely on: base/quote mints, the curve, the heart as user, its ATAs, the program.
pub(crate) fn quote_roles(seg: &[AccountView], base: &Address, quote: &Address, user: &Address, base_ata: &Address, curve: &Address, prog_idx: usize) -> ProgramResult {
    let at = |i: usize| seg.get(i).map(|a| *a.address());
    let ok = at(1) == Some(*base) && at(2) == Some(*quote) && at(10) == Some(*curve) && at(13) == Some(*user)
        && at(14) == Some(*base_ata) && at(prog_idx) == Some(PUMP);
    if ok { Ok(()) } else { Err(DefibError::BadPda.into()) }
}
