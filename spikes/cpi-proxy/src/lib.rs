//! Spike: forwards one instruction to `accounts[0]` (target program) and signs
//! for PDA ["escrow", bump] of this program. Used to check whether pump.fun
//! accepts `create_v2` / `buy` invoked via CPI with a PDA as payer/creator.



use pinocchio::{
    cpi::{invoke_signed_with_slice, Seed, Signer},
    entrypoint,
    error::ProgramError,
    instruction::{InstructionAccount, InstructionView},
    AccountView, Address, ProgramResult,
};

entrypoint!(process);

fn process(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    let (&bump, inner) = data.split_first().ok_or(ProgramError::InvalidInstructionData)?;
    let bump_arr = [bump];
    let pda = Address::create_program_address(&[b"escrow", &bump_arr], program_id)
        .map_err(|_| ProgramError::InvalidSeeds)?;
    let (target, rest) = accounts.split_first().ok_or(ProgramError::NotEnoughAccountKeys)?;
    let metas: Vec<InstructionAccount> = rest
        .iter()
        .map(|a| {
            InstructionAccount::new(a.address(), a.is_writable(), a.is_signer() || a.address() == &pda)
        })
        .collect();
    let ix = InstructionView { program_id: target.address(), data: inner, accounts: &metas };
    let seeds = [Seed::from(b"escrow"), Seed::from(&bump_arr)];
    let signer = Signer::from(&seeds);
    invoke_signed_with_slice(&ix, rest, &[signer])
}
