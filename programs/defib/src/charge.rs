//! Charge threshold math (pure, integer-only; unit-tested on the host).
//!
//!   R   = EMA of fee inflow (lamports/min), half-life `half_life_secs`, updated on each sync.
//!   T_n = clamp(R · W, T_{n-1} · decay, T_{n-1} · growth), then clamp to [t_min, t_max].
//!   Quiet: if no discharge for 3·W, T eases by `decay` once per W (never below t_min).
use crate::state::Params;

const Q: u128 = 1_000_000_000; // fixed-point one

/// 2^(-dt/half) in Q fixed point.
pub fn decay_factor(dt_secs: u64, half_life_secs: u32) -> u128 {
    let half = half_life_secs.max(1) as u64;
    let n = dt_secs / half;
    if n >= 60 {
        return 0;
    }
    // 2^-f for the fractional part, exact to ~1e-9 via binary expansion of f (20 bits)
    const C: [u128; 20] = [707106781, 840896415, 917004043, 957603281, 978572062, 989228013, 994599423, 997296056, 998647113, 999323328, 999661606, 999830789, 999915391, 999957695, 999978847, 999989423, 999994712, 999997356, 999998678, 999999339];
    let mut frac = ((dt_secs % half) as u128) << 20;
    frac /= half as u128; // f in 1/2^20 units
    let mut r = Q;
    for (k, c) in C.iter().enumerate() {
        if frac & (1 << (19 - k)) != 0 {
            r = r * c / Q;
        }
    }
    r >> n
}

/// Updated EMA of inflow (lamports/min) after `delta` lamports arrived over `dt_secs`.
pub fn update_ema(ema_lpm: u64, delta: u64, dt_secs: u64, half_life_secs: u32) -> u64 {
    let dt = dt_secs.max(1);
    let a = decay_factor(dt, half_life_secs);
    let sample = (delta as u128) * 60 / dt as u128;
    ((ema_lpm as u128 * a + sample * (Q - a)) / Q).min(u64::MAX as u128) as u64
}

/// Threshold for the next discharge, computed at discharge time.
pub fn next_threshold(prev: u64, ema_lpm: u64, p: &Params) -> u64 {
    let target = (ema_lpm as u128) * p.window_secs as u128 / 60;
    let lo = prev as u128 * p.decay_bps as u128 / 10_000;
    let hi = prev as u128 * p.growth_bps as u128 / 10_000;
    let t = target.clamp(lo.min(hi), hi.max(lo));
    (t.clamp(p.t_min as u128, p.t_max as u128)) as u64
}

/// Quiet easing: returns (new_threshold, new_last_discharge_ts).
pub fn quiet_ease(threshold: u64, last_discharge_ts: i64, now: i64, p: &Params) -> (u64, i64) {
    let w = p.window_secs as i64;
    if now - last_discharge_ts > 3 * w && threshold > p.t_min {
        let t = (threshold as u128 * p.decay_bps as u128 / 10_000) as u64;
        (t.max(p.t_min), last_discharge_ts + w)
    } else {
        (threshold, last_discharge_ts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::LAMPORTS_PER_SOL as S;

    pub fn params() -> Params {
        Params {
            t_min: S / 10, t_max: 50 * S, window_secs: 600, growth_bps: 15_000, decay_bps: 8_000, half_life_secs: 1_200,
            claim_min: S / 20, heart_capital_bps: 5_000, dip_bps: 300, up_bps: 800, buy_frac_bps: 1_500,
            sell_frac_bps: 1_000, burn_bps: 2_000, quiet_secs: 75, quiet_frac_bps: 150, cooldown_slots: 2,
            ref_alpha_bps: 500, crank_comp_lamports: 10_000, creator_fee_bps: 100,
        }
    }

    #[test]
    fn decay_matches_float() {
        for (dt, half) in [(0u64, 1200u32), (600, 1200), (1200, 1200), (1800, 1200), (7, 60), (3599, 1200)] {
            let got = decay_factor(dt, half) as f64 / 1e9;
            let want = 0.5f64.powf(dt as f64 / half as f64);
            assert!((got - want).abs() < 2e-6, "dt={dt} half={half} got={got} want={want}");
        }
        assert_eq!(decay_factor(1_000_000, 60), 0);
    }

    #[test]
    fn ema_converges_to_constant_flow() {
        // 0.01 SOL every 60 s → 0.01 SOL/min
        let mut ema = 0;
        for _ in 0..500 { ema = update_ema(ema, S / 100, 60, 1_200); }
        let r = ema as f64 / (S / 100) as f64;
        assert!((r - 1.0).abs() < 0.01, "ratio {r}");
    }

    #[test]
    fn threshold_growth_and_decay_are_bounded() {
        let p = params();
        // huge flow: growth capped at ×1.5
        assert_eq!(next_threshold(S, 1_000 * S, &p), S * 3 / 2);
        // no flow: eases ×0.8 but not below t_min
        assert_eq!(next_threshold(S, 0, &p), S * 8 / 10);
        assert_eq!(next_threshold(S / 10, 0, &p), S / 10);
        // flow matching the window: target = R·W
        let r = S / 10 / 10; // 0.01 SOL/min → 0.1 SOL per 10 min
        assert_eq!(next_threshold(S / 10, r, &p), S / 10);
        // t_max cap
        assert_eq!(next_threshold(49 * S, 1_000 * S, &p), 50 * S);
    }

    #[test]
    fn quiet_easing_once_per_window() {
        let p = params();
        let (t, ts) = quiet_ease(S, 0, 1_801, &p);
        assert_eq!((t, ts), (S * 8 / 10, 600));
        let (t2, ts2) = quiet_ease(t, ts, 1_801, &p); // same moment: not yet 3·W past the moved mark
        assert_eq!((t2, ts2), (t, ts));
        let (t3, _) = quiet_ease(S / 10, 0, 10_000, &p);
        assert_eq!(t3, S / 10);
    }

    #[test]
    fn params_bounds() {
        let mut p = params();
        assert!(p.validate().is_ok());
        p.crank_comp_lamports = 10_001; assert!(p.validate().is_err());
        p = params(); p.creator_fee_bps = 101; assert!(p.validate().is_err());
        p = params(); p.buy_frac_bps = 3_001; assert!(p.validate().is_err());
        p = params(); p.t_max = p.t_min - 1; assert!(p.validate().is_err());
    }
}
