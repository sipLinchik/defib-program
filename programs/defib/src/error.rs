use pinocchio::error::ProgramError;

/// Custom errors. Codes are stable: the site, crank and tests match on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum DefibError {
    /// Signer is not the configured operator.
    NotOperator = 6000,
    /// Signer is not the configured selector.
    NotSelector = 6001,
    /// A parameter is outside the bounds compiled into the program.
    ParamOutOfBounds = 6002,
    /// $DEFIB mint was already set; it can be set only once.
    DefibMintAlreadySet = 6003,
    /// Program is paused.
    Paused = 6004,
    /// An account address does not match the expected PDA.
    BadPda = 6005,
    /// Account is not owned by the expected program.
    BadOwner = 6006,
    /// Account data has the wrong discriminator or size.
    BadAccountData = 6007,
    /// Signer is not the program upgrade authority (initialize).
    NotUpgradeAuthority = 6008,
    /// Already initialized.
    AlreadyInitialized = 6009,
    /// Arithmetic overflow.
    MathOverflow = 6010,
    /// Charge has not reached the threshold.
    BelowThreshold = 6011,
    /// Wrong external program id passed for a CPI.
    BadProgram = 6012,
    /// Rebirth is not in the stage this instruction expects.
    WrongStage = 6013,
    /// heart_tick: the program's decision needs the other account segment (1 = buy, 2 = sell).
    HeartModeMismatch = 6014,
}

impl From<DefibError> for ProgramError {
    fn from(e: DefibError) -> Self {
        ProgramError::Custom(e as u32)
    }
}
