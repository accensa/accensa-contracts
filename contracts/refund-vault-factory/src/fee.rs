use crate::Error;
use accensa_common::math::apply_fee_bps;
use soroban_sdk::Env;

pub const MAX_FEE_BPS: u32 = 500; // 5% hardcap

pub fn validate_fee_cap(_env: &Env, fee_bps: u32) -> Result<(), Error> {
    if fee_bps > MAX_FEE_BPS {
        return Err(Error::FeeExceedsHardcap);
    }
    Ok(())
}

/// Compute the fee for `amount` at the bps rate for `tier`, using the shared
/// checked fee primitive so overflow is reported instead of wrapping.
pub fn extract_fee(_env: &Env, amount: i128, tier: u32) -> Result<i128, Error> {
    let fee_bps = match tier {
        1 => 300,         // 3%
        2 => 200,         // 2%
        3 => 100,         // 1%
        _ => MAX_FEE_BPS, // 5% default
    };
    apply_fee_bps(amount, fee_bps).map_err(|_| Error::MathOverflow)
}
