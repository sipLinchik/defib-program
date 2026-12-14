//! airdrop — permissionless. Distributes the tokens bought at launch (held by the escrow's ATA)
//! to the list committed by hash in `discharge_begin` (`Rebirth.airdrop_root`).
//! Guards: list must hash to the committed root; every recipient must currently hold the original
//! coin or $DEFIB (token account with balance > 0), so a stolen selector key cannot route tokens to arbitrary
//! wallets. ATAs are paid from the escrow reserve; the unused reserve goes to the heart vault.
use crate::{error::DefibError, launch::*, state::*, sys, *};
use pinocchio::{
    cpi::{invoke_signed, Seed, Signer},
    instruction::{InstructionAccount, InstructionView},
};

pub const MAX_RECIPIENTS: usize = 20;
const TOKEN_PROGRAM: Address = Address::new_from_array([6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77, 131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252]); // Token-2022 (pump mints)
const SPL_TOKEN: Address = Address::new_from_array([6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237, 95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169]); // TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA
const PUMP_DECIMALS: u8 = 6;

pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    #[allow(unused_mut)]
    let mut out = [0u8; 32];
    #[cfg(any(target_os = "solana", target_arch = "bpf"))]
    unsafe {
        pinocchio::syscalls::sol_sha256(parts as *const _ as *const u8, parts.len() as u64, out.as_mut_ptr());
    }
    #[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
    { let _ = parts; }
    out
}

/// data: count u8, then count × (owner [32], share_bps u16)   (shares sum to 10_000) [, start u8]
/// accounts: [payer (s,w), config, rebirth (w), escrow (w), mint, escrow_ata (w), heart_vault (w),
///   token_2022, ata_program, system] + k × [owner, owner_ata (w), owner_holding_token_account]
/// Batches: the full list is always sent (it must hash to the root); the accounts cover recipients
/// `start .. start + k` and `start` must equal the stored progress, so nobody is paid twice. Without the
/// trailing `start` byte it is 0; one batch with all recipients is the original single-tx airdrop.
/// (A tx may lock at most 64 accounts on mainnet: 20 recipients × 3 accounts need two batches.)
pub fn airdrop(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let (&count, rest) = data.split_first().ok_or(ProgramError::InvalidInstructionData)?;
    let count = count as usize;
    if count == 0 || count > MAX_RECIPIENTS || rest.len() < count * 34 { return Err(ProgramError::InvalidInstructionData); }
    let (list, tail) = rest.split_at(count * 34);
    let start = match tail { [] => 0usize, [s] => *s as usize, _ => return Err(ProgramError::InvalidInstructionData) };
    if start >= count { return Err(ProgramError::InvalidInstructionData); }
    if accounts.len() < 13 { return Err(ProgramError::NotEnoughAccountKeys); }
    let k = ((accounts.len() - 10) / 3).min(count - start); // extra trailing accounts are ignored (as before)
    let (fixed, rec) = accounts.split_at_mut(10);
    let [_payer, config, rebirth, escrow, mint, escrow_ata, heart_vault, token, ata_prog, system] = fixed else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let cfg = load_config(program_id, config)?;
    if cfg.paused { return Err(DefibError::Paused.into()); }
    if !rebirth.owned_by(program_id) { return Err(DefibError::BadOwner.into()); }
    let mut rb = Rebirth::load(&rebirth.try_borrow()?)?;
    if rb.stage != Stage::Launched as u8 { return Err(DefibError::WrongStage.into()); }
    if start != rb.airdrop_done as usize { return Err(DefibError::BadAccountData.into()); }
    let n_le = rb.n.to_le_bytes();
    expect_pda(rebirth, &[SEED_REBIRTH, &n_le], rb.bump, program_id)?;
    expect_pda(escrow, &[SEED_ESCROW, &n_le], rb.escrow_bump, program_id)?;
    if mint.address() != &rb.new_mint { return Err(DefibError::BadPda.into()); }
    let (hv, _) = find_pda(&[SEED_HEART, rb.new_mint.as_ref()], program_id);
    if heart_vault.address() != &hv { return Err(DefibError::BadPda.into()); }
    if token.address() != &TOKEN_PROGRAM || ata_prog.address() != &ATA_PROGRAM { return Err(DefibError::BadProgram.into()); }
    let (want_ata, _) = Address::find_program_address(&[escrow.address().as_ref(), TOKEN_PROGRAM.as_ref(), mint.address().as_ref()], &ATA_PROGRAM);
    if escrow_ata.address() != &want_ata { return Err(DefibError::BadPda.into()); }

    // list must match the committed root and split exactly 100%
    if sha256(&[&[count as u8], list]) != rb.airdrop_root { return Err(DefibError::BadAccountData.into()); }
    let sum_bps: u32 = (0..count).map(|i| u16::from_le_bytes([list[i * 34 + 32], list[i * 34 + 33]]) as u32).sum();
    if sum_bps != 10_000 { return Err(DefibError::BadAccountData.into()); }
    let balance = || -> Result<u64, ProgramError> {
        let d = escrow_ata.try_borrow()?;
        Ok(u64::from_le_bytes(d.get(64..72).ok_or(DefibError::BadAccountData)?.try_into().unwrap()))
    };
    // pro-rata base = the escrow's tokens before the first batch
    if start == 0 { rb.airdrop_total = balance()?; }
    let total = rb.airdrop_total;
    let eb = [rb.escrow_bump];
    let seeds = [Seed::from(SEED_ESCROW), Seed::from(&n_le), Seed::from(&eb)];
    for j in 0..k {
        let i = start + j;
        let e = &list[i * 34..(i + 1) * 34];
        let owner_key = Address::new_from_array(e[0..32].try_into().unwrap());
        let bps = u16::from_le_bytes([e[32], e[33]]) as u32;
        let (owner, rest) = rec[j * 3..].split_first().unwrap();
        let (owner_ata, rest) = rest.split_first().unwrap();
        let holding = &rest[0];
        if owner.address() != &owner_key { return Err(DefibError::BadAccountData.into()); }
        // recipient must hold the original coin or $DEFIB (once set) right now
        if !(holding.owned_by(&TOKEN_PROGRAM) || holding.owned_by(&SPL_TOKEN)) { return Err(DefibError::BadOwner.into()); }
        {
            let h = holding.try_borrow()?;
            let amount = h.get(64..72).map(|b| u64::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
            let hm = h.get(0..32);
            let mint_ok = hm == Some(rb.original_mint.as_ref()) || (cfg.defib_mint_set && hm == Some(cfg.defib_mint.as_ref()));
            if !mint_ok || h.get(32..64) != Some(owner_key.as_ref()) || amount == 0 {
                return Err(DefibError::BadAccountData.into());
            }
        }
        // ATA (idempotent) paid by escrow reserve
        let metas = [
            InstructionAccount::writable_signer(escrow.address()), InstructionAccount::writable(owner_ata.address()),
            InstructionAccount::readonly(owner.address()), InstructionAccount::readonly(mint.address()),
            InstructionAccount::readonly(system.address()), InstructionAccount::readonly(token.address()),
        ];
        let ix = InstructionView { program_id: &ATA_PROGRAM, data: &[1], accounts: &metas };
        invoke_signed(&ix, &[&*escrow, owner_ata, owner, &*mint, &*system, &*token], &[Signer::from(&seeds)])?;
        // amount: pro rata of the first batch's balance; the last recipient takes what is left (rounding remainder)
        let amt = if i + 1 == count { balance()? } else { (total as u128 * bps as u128 / 10_000) as u64 };
        let mut d = [0u8; 10];
        d[0] = 12; // TransferChecked
        d[1..9].copy_from_slice(&amt.to_le_bytes());
        d[9] = PUMP_DECIMALS;
        let metas = [
            InstructionAccount::writable(escrow_ata.address()), InstructionAccount::readonly(mint.address()),
            InstructionAccount::writable(owner_ata.address()), InstructionAccount::readonly_signer(escrow.address()),
        ];
        let ix = InstructionView { program_id: &TOKEN_PROGRAM, data: &d, accounts: &metas };
        invoke_signed(&ix, &[&*escrow_ata, &*mint, owner_ata, &*escrow], &[Signer::from(&seeds)])?;
    }
    rb.airdrop_done = (start + k) as u8;
    if start + k < count { return rb.store(&mut rebirth.try_borrow_mut()?); }

    // unused reserve → heart vault (escrow keeps nothing it doesn't need)
    let left = escrow.lamports();
    if left > 0 { sys::transfer_signed(escrow, heart_vault, left, &[SEED_ESCROW, &n_le, &eb])?; }
    rb.stage = Stage::Done as u8;
    rb.store(&mut rebirth.try_borrow_mut()?)
}
