//! Minimal System Program CPI helpers (pinocchio 0.12; pinocchio-system targets 0.11).
use pinocchio::{
    cpi::{invoke, invoke_signed, Seed, Signer},
    instruction::{InstructionAccount, InstructionView},
    AccountView, Address, ProgramResult,
};

use crate::SYSTEM_PROGRAM;

/// Create a program-owned account at a PDA (`to` signs via `seeds`), funded by `from`.
pub fn create_pda_account(
    from: &AccountView, to: &AccountView, lamports: u64, space: u64, owner: &Address, seeds: &[&[u8]],
) -> ProgramResult {
    let mut data = [0u8; 52];
    data[0..4].copy_from_slice(&0u32.to_le_bytes());
    data[4..12].copy_from_slice(&lamports.to_le_bytes());
    data[12..20].copy_from_slice(&space.to_le_bytes());
    data[20..52].copy_from_slice(owner.as_ref());
    let metas = [InstructionAccount::writable_signer(from.address()), InstructionAccount::writable_signer(to.address())];
    let ix = InstructionView { program_id: &SYSTEM_PROGRAM, data: &data, accounts: &metas };
    let seeds: [Seed; 4] = core::array::from_fn(|i| Seed::from(seeds.get(i).copied().unwrap_or(&[])));
    let n = seeds.iter().position(|s| s.is_empty()).unwrap_or(4);
    invoke_signed(&ix, &[from, to], &[Signer::from(&seeds[..n])])
}

/// Plain transfer from a signing wallet.
pub fn transfer(from: &AccountView, to: &AccountView, lamports: u64) -> ProgramResult {
    let mut data = [0u8; 12];
    data[0..4].copy_from_slice(&2u32.to_le_bytes());
    data[4..12].copy_from_slice(&lamports.to_le_bytes());
    let metas = [InstructionAccount::writable_signer(from.address()), InstructionAccount::writable(to.address())];
    let ix = InstructionView { program_id: &SYSTEM_PROGRAM, data: &data, accounts: &metas };
    invoke(&ix, &[from, to])
}

/// Transfer out of a system-owned PDA vault (signed by its seeds). Used only by money paths
/// whose destinations are fixed by program rules (pump buy, heart vault) — never to an arbitrary wallet.
pub fn transfer_signed(from: &AccountView, to: &AccountView, lamports: u64, seeds: &[&[u8]]) -> ProgramResult {
    let mut data = [0u8; 12];
    data[0..4].copy_from_slice(&2u32.to_le_bytes());
    data[4..12].copy_from_slice(&lamports.to_le_bytes());
    let metas = [InstructionAccount::writable_signer(from.address()), InstructionAccount::writable(to.address())];
    let ix = InstructionView { program_id: &SYSTEM_PROGRAM, data: &data, accounts: &metas };
    let seeds: [Seed; 4] = core::array::from_fn(|i| Seed::from(seeds.get(i).copied().unwrap_or(&[])));
    let n = seeds.iter().position(|s| s.is_empty()).unwrap_or(4);
    invoke_signed(&ix, &[from, to], &[Signer::from(&seeds[..n])])
}

/// Create a program-owned account where both `from` (a system PDA vault) and `to` (new PDA) sign via seeds.
pub fn create_account_signed(
    from: &AccountView, to: &AccountView, lamports: u64, space: u64, owner: &Address, signers: &[Signer],
) -> ProgramResult {
    let mut data = [0u8; 52];
    data[0..4].copy_from_slice(&0u32.to_le_bytes());
    data[4..12].copy_from_slice(&lamports.to_le_bytes());
    data[12..20].copy_from_slice(&space.to_le_bytes());
    data[20..52].copy_from_slice(owner.as_ref());
    let metas = [InstructionAccount::writable_signer(from.address()), InstructionAccount::writable_signer(to.address())];
    let ix = InstructionView { program_id: &SYSTEM_PROGRAM, data: &data, accounts: &metas };
    invoke_signed(&ix, &[from, to], signers)
}
