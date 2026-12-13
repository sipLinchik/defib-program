//! Account layouts. Explicit little-endian encoding at fixed offsets: no unsafe casts,
//! no alignment assumptions, identical layout on every client.
use crate::error::DefibError;
use pinocchio::{error::ProgramError, Address};

pub const CONFIG_DISC: u8 = 0xD1;
pub const CONFIG_VERSION: u8 = 1;

pub const SEED_CONFIG: &[u8] = b"config";
pub const SEED_CHARGE: &[u8] = b"charge";
pub const SEED_BURN: &[u8] = b"burn";

pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

/// Tunable parameters. Every field has bounds compiled into the program (see `Params::validate`):
/// the operator can move them only inside those bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    // charge threshold
    pub t_min: u64,
    pub t_max: u64,
    pub window_secs: u32,
    pub growth_bps: u16,
    pub decay_bps: u16,
    pub half_life_secs: u32,
    pub claim_min: u64,
    // discharge split
    pub heart_capital_bps: u16,
    // heart
    pub dip_bps: u16,
    pub up_bps: u16,
    pub buy_frac_bps: u16,
    pub sell_frac_bps: u16,
    pub burn_bps: u16,
    pub quiet_secs: u32,
    pub quiet_frac_bps: u16,
    pub cooldown_slots: u16,
    pub ref_alpha_bps: u16,
    pub crank_comp_lamports: u32,
    pub creator_fee_bps: u16,
}

pub const PARAMS_LEN: usize = 8 + 8 + 4 + 2 + 2 + 4 + 8 + 2 + 2 + 2 + 2 + 2 + 2 + 4 + 2 + 2 + 2 + 4 + 2;

impl Params {
    /// Bounds compiled into the program. Changing them requires a program upgrade (multisig).
    pub fn validate(&self) -> Result<(), ProgramError> {
        let ok = (LAMPORTS_PER_SOL / 100..=10 * LAMPORTS_PER_SOL).contains(&self.t_min)
            && self.t_max >= self.t_min
            && self.t_max <= 1_000 * LAMPORTS_PER_SOL
            && (60..=7_200).contains(&self.window_secs)
            && (10_000..=30_000).contains(&self.growth_bps)
            && (5_000..=9_900).contains(&self.decay_bps)
            && (60..=86_400).contains(&self.half_life_secs)
            && (LAMPORTS_PER_SOL / 1_000..=5 * LAMPORTS_PER_SOL).contains(&self.claim_min)
            && (1_000..=9_000).contains(&self.heart_capital_bps)
            && (100..=2_500).contains(&self.dip_bps)
            && (100..=2_500).contains(&self.up_bps)
            && (1..=3_000).contains(&self.buy_frac_bps)
            && (1..=3_000).contains(&self.sell_frac_bps)
            && (1_000..=5_000).contains(&self.burn_bps)
            && (10..=86_400).contains(&self.quiet_secs)
            && (1..=500).contains(&self.quiet_frac_bps)
            && (1..=1_000).contains(&self.cooldown_slots)
            && (1..=5_000).contains(&self.ref_alpha_bps)
            && self.crank_comp_lamports <= 10_000
            && self.creator_fee_bps <= 100;
        if ok { Ok(()) } else { Err(DefibError::ParamOutOfBounds.into()) }
    }

    pub fn read(r: &mut Reader) -> Result<Self, ProgramError> {
        Ok(Self {
            t_min: r.u64()?, t_max: r.u64()?, window_secs: r.u32()?, growth_bps: r.u16()?, decay_bps: r.u16()?,
            half_life_secs: r.u32()?, claim_min: r.u64()?, heart_capital_bps: r.u16()?, dip_bps: r.u16()?,
            up_bps: r.u16()?, buy_frac_bps: r.u16()?, sell_frac_bps: r.u16()?, burn_bps: r.u16()?,
            quiet_secs: r.u32()?, quiet_frac_bps: r.u16()?, cooldown_slots: r.u16()?, ref_alpha_bps: r.u16()?,
            crank_comp_lamports: r.u32()?, creator_fee_bps: r.u16()?,
        })
    }

    pub fn write(&self, w: &mut Writer) -> Result<(), ProgramError> {
        w.u64(self.t_min)?; w.u64(self.t_max)?; w.u32(self.window_secs)?; w.u16(self.growth_bps)?;
        w.u16(self.decay_bps)?; w.u32(self.half_life_secs)?; w.u64(self.claim_min)?; w.u16(self.heart_capital_bps)?;
        w.u16(self.dip_bps)?; w.u16(self.up_bps)?; w.u16(self.buy_frac_bps)?; w.u16(self.sell_frac_bps)?;
        w.u16(self.burn_bps)?; w.u32(self.quiet_secs)?; w.u16(self.quiet_frac_bps)?; w.u16(self.cooldown_slots)?;
        w.u16(self.ref_alpha_bps)?; w.u32(self.crank_comp_lamports)?; w.u16(self.creator_fee_bps)
    }
}

/// Global config + charge state. PDA ["config"].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub bump: u8,
    pub charge_bump: u8,
    pub burn_bump: u8,
    pub paused: bool,
    pub defib_mint_set: bool,
    pub operator: Address,
    pub selector: Address,
    pub defib_mint: Address,
    pub params: Params,
    // charge state
    /// Current discharge threshold, lamports (net of the vault's rent-exempt base).
    pub threshold: u64,
    /// EMA of fee inflow, lamports per minute.
    pub ema_flow_lpm: u64,
    /// Charge (lamports above base) already accounted for in the EMA.
    pub accounted: u64,
    pub last_sync_ts: i64,
    pub last_discharge_ts: i64,
    pub discharges: u64,
}

pub const CONFIG_LEN: usize = 2 + 5 + 32 * 3 + PARAMS_LEN + 8 * 6 + 64 /* reserve */;

impl Config {
    pub fn load(data: &[u8]) -> Result<Self, ProgramError> {
        if data.len() != CONFIG_LEN || data[0] != CONFIG_DISC || data[1] != CONFIG_VERSION {
            return Err(DefibError::BadAccountData.into());
        }
        let mut r = Reader::new(&data[2..]);
        Ok(Self {
            bump: r.u8()?, charge_bump: r.u8()?, burn_bump: r.u8()?, paused: r.u8()? != 0, defib_mint_set: r.u8()? != 0,
            operator: r.addr()?, selector: r.addr()?, defib_mint: r.addr()?, params: Params::read(&mut r)?,
            threshold: r.u64()?, ema_flow_lpm: r.u64()?, accounted: r.u64()?, last_sync_ts: r.i64()?,
            last_discharge_ts: r.i64()?, discharges: r.u64()?,
        })
    }

    pub fn store(&self, data: &mut [u8]) -> Result<(), ProgramError> {
        if data.len() != CONFIG_LEN { return Err(DefibError::BadAccountData.into()); }
        data[0] = CONFIG_DISC;
        data[1] = CONFIG_VERSION;
        let mut w = Writer::new(&mut data[2..]);
        w.u8(self.bump)?; w.u8(self.charge_bump)?; w.u8(self.burn_bump)?; w.u8(self.paused as u8)?;
        w.u8(self.defib_mint_set as u8)?; w.addr(&self.operator)?; w.addr(&self.selector)?; w.addr(&self.defib_mint)?;
        self.params.write(&mut w)?;
        w.u64(self.threshold)?; w.u64(self.ema_flow_lpm)?; w.u64(self.accounted)?; w.i64(self.last_sync_ts)?;
        w.i64(self.last_discharge_ts)?; w.u64(self.discharges)
    }
}

// ---------------- byte codec ----------------
pub struct Reader<'a> { buf: &'a [u8], pos: usize }
impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self { Self { buf, pos: 0 } }
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProgramError> {
        let end = self.pos.checked_add(n).ok_or(ProgramError::InvalidInstructionData)?;
        let s = self.buf.get(self.pos..end).ok_or(ProgramError::InvalidInstructionData)?;
        self.pos = end;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, ProgramError> { Ok(self.take(1)?[0]) }
    pub fn u16(&mut self) -> Result<u16, ProgramError> { Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap())) }
    pub fn u32(&mut self) -> Result<u32, ProgramError> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    pub fn u64(&mut self) -> Result<u64, ProgramError> { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    pub fn i64(&mut self) -> Result<i64, ProgramError> { Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    pub fn addr(&mut self) -> Result<Address, ProgramError> {
        let b: [u8; 32] = self.take(32)?.try_into().unwrap();
        Ok(Address::from(b))
    }
    pub fn remaining(&self) -> usize { self.buf.len() - self.pos }
}

pub struct Writer<'a> { buf: &'a mut [u8], pos: usize }
impl<'a> Writer<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self { Self { buf, pos: 0 } }
    fn put(&mut self, b: &[u8]) -> Result<(), ProgramError> {
        let end = self.pos + b.len();
        self.buf.get_mut(self.pos..end).ok_or(ProgramError::AccountDataTooSmall)?.copy_from_slice(b);
        self.pos = end;
        Ok(())
    }
    pub fn u8(&mut self, v: u8) -> Result<(), ProgramError> { self.put(&[v]) }
    pub fn u16(&mut self, v: u16) -> Result<(), ProgramError> { self.put(&v.to_le_bytes()) }
    pub fn u32(&mut self, v: u32) -> Result<(), ProgramError> { self.put(&v.to_le_bytes()) }
    pub fn u64(&mut self, v: u64) -> Result<(), ProgramError> { self.put(&v.to_le_bytes()) }
    pub fn i64(&mut self, v: i64) -> Result<(), ProgramError> { self.put(&v.to_le_bytes()) }
    pub fn addr(&mut self, a: &Address) -> Result<(), ProgramError> { self.put(a.as_ref()) }
}
