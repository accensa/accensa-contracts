//! Compound-style interest accrual for the insurance pool (issue #445).
//!
//! Fixed-point math at [`PRECISION`] (1e18), higher precision than the
//! treasury accumulator (1e9) because per-second interest rates are tiny.
//!
//! # Model
//!
//! - **Utilization.** `borrowed / supplied`, clamped to
//!   `[0, MAX_UTILIZATION_BPS]` (10 000 bps = 100%).
//! - **Algorithmic borrow rate.** `BASE_RATE_BPS + SLOPE_BPS * utilization`,
//!   converted to a per-second rate in [`PRECISION`] scale.
//! - **Supply rate.** The borrow rate scaled by utilization and reduced by
//!   the protocol reserve factor: `borrow_rate * util * (1 - reserve)`.
//! - **Index accrual.** `index * (1 + rate * dt)` in fixed point. Indexes
//!   start at [`PRECISION`] (1.0) so principal multiplies cleanly.

use crate::Error;

/// Fixed-point scale: 1.0 is `PRECISION`.
pub const PRECISION: i128 = 1_000_000_000_000_000_000; // 1e18
/// Seconds in a year (365 days).
pub const SECONDS_PER_YEAR: i128 = 31_536_000;
/// Protocol reserve factor in basis points (10%).
pub const RESERVE_FACTOR_BPS: i128 = 1_000;
/// Base borrow rate in annual basis points (2%).
pub const BASE_RATE_BPS: i128 = 200;
/// Slope in annual basis points at 100% utilization (100%).
pub const SLOPE_BPS: i128 = 10_000;
/// Maximum utilization in basis points.
pub const MAX_UTILIZATION_BPS: i128 = 10_000;

/// Utilization in basis points (0–10000), clamped.
///
/// Empty supply with any borrow reports full utilization; empty supply with
/// no borrow reports zero.
pub fn utilization_ratio(borrowed: i128, supplied: i128) -> i128 {
    if borrowed <= 0 {
        return 0;
    }
    if supplied <= 0 {
        return MAX_UTILIZATION_BPS;
    }
    let util = borrowed
        .checked_mul(MAX_UTILIZATION_BPS)
        .map(|v| v / supplied)
        .unwrap_or(MAX_UTILIZATION_BPS);
    util.clamp(0, MAX_UTILIZATION_BPS)
}

/// Algorithmic borrow rate: `base + slope * utilization`, returned as a
/// per-second rate in [`PRECISION`] scale.
///
/// Overflow is reported as [`Error::ArithmeticOverflow`] rather than folded
/// into a rate of `0`: a silent zero would stop interest accruing for every
/// borrower while the pool kept running.
pub fn borrow_rate(utilization_bps: i128) -> Result<i128, Error> {
    rate_from_curve(
        utilization_bps,
        BASE_RATE_BPS,
        SLOPE_BPS,
        SECONDS_PER_YEAR,
        PRECISION,
    )
}

/// The rate curve with its parameters passed in, so the overflow paths can be
/// exercised with values the fixed constants never reach.
fn rate_from_curve(
    utilization_bps: i128,
    base_rate_bps: i128,
    slope_bps: i128,
    seconds_per_year: i128,
    precision: i128,
) -> Result<i128, Error> {
    let util = utilization_bps.clamp(0, MAX_UTILIZATION_BPS);
    let annual_bps = slope_bps
        .checked_mul(util)
        .map(|v| v / MAX_UTILIZATION_BPS)
        .and_then(|slope| base_rate_bps.checked_add(slope))
        .ok_or(Error::ArithmeticOverflow)?;
    let denom = 10_000i128
        .checked_mul(seconds_per_year)
        .ok_or(Error::ArithmeticOverflow)?;
    annual_bps
        .checked_mul(precision)
        .map(|v| v / denom)
        .ok_or(Error::ArithmeticOverflow)
}

#[cfg(test)]
mod rate_overflow_tests {
    use super::*;

    #[test]
    fn matches_public_rate_for_real_constants() {
        for u in [0, 1, 5_000, 10_000] {
            assert_eq!(
                rate_from_curve(u, BASE_RATE_BPS, SLOPE_BPS, SECONDS_PER_YEAR, PRECISION),
                borrow_rate(u)
            );
        }
    }

    #[test]
    fn slope_overflow_is_an_error_not_zero() {
        let r = rate_from_curve(
            10_000,
            BASE_RATE_BPS,
            i128::MAX,
            SECONDS_PER_YEAR,
            PRECISION,
        );
        assert_eq!(r, Err(Error::ArithmeticOverflow));
    }

    #[test]
    fn base_plus_slope_overflow_is_an_error_not_zero() {
        let r = rate_from_curve(10_000, i128::MAX, SLOPE_BPS, SECONDS_PER_YEAR, PRECISION);
        assert_eq!(r, Err(Error::ArithmeticOverflow));
    }

    #[test]
    fn denominator_overflow_is_an_error_not_one() {
        let r = rate_from_curve(0, BASE_RATE_BPS, SLOPE_BPS, i128::MAX, PRECISION);
        assert_eq!(r, Err(Error::ArithmeticOverflow));
    }

    #[test]
    fn precision_overflow_is_an_error_not_zero() {
        let r = rate_from_curve(0, BASE_RATE_BPS, SLOPE_BPS, SECONDS_PER_YEAR, i128::MAX);
        assert_eq!(r, Err(Error::ArithmeticOverflow));
    }
}

/// Supply rate: `borrow_rate * utilization * (1 - reserve_factor)`, in
/// [`PRECISION`] scale.
pub fn supply_rate(borrow_rate: i128, utilization_bps: i128) -> i128 {
    let util = utilization_bps.clamp(0, MAX_UTILIZATION_BPS);
    let keep_bps = MAX_UTILIZATION_BPS - RESERVE_FACTOR_BPS;
    let denom = 10_000i128 * 10_000i128;
    borrow_rate
        .checked_mul(util)
        .and_then(|v| v.checked_mul(keep_bps))
        .map(|v| v / denom)
        .unwrap_or(0)
}

/// `new_borrow_index = borrow_index * (1 + borrow_rate * dt)` in fixed point.
pub fn accrue_interest(borrow_index: i128, borrow_rate: i128, dt: i128) -> Result<i128, Error> {
    if dt <= 0 {
        return Ok(borrow_index);
    }
    let growth = borrow_rate
        .checked_mul(dt)
        .ok_or(Error::ArithmeticOverflow)?;
    let factor = PRECISION
        .checked_add(growth)
        .ok_or(Error::ArithmeticOverflow)?;
    borrow_index
        .checked_mul(factor)
        .ok_or(Error::ArithmeticOverflow)
        .map(|v| v / PRECISION)
}

/// `new_supply_index = supply_index * (1 + supply_rate * dt)` in fixed point.
pub fn accrue_supply(supply_index: i128, supply_rate: i128, dt: i128) -> Result<i128, Error> {
    if dt <= 0 {
        return Ok(supply_index);
    }
    let growth = supply_rate
        .checked_mul(dt)
        .ok_or(Error::ArithmeticOverflow)?;
    let factor = PRECISION
        .checked_add(growth)
        .ok_or(Error::ArithmeticOverflow)?;
    supply_index
        .checked_mul(factor)
        .ok_or(Error::ArithmeticOverflow)
        .map(|v| v / PRECISION)
}
