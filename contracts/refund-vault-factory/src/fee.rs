use crate::Error;
use soroban_sdk::Env;

pub const MAX_FEE_BPS: u32 = 500; // 5% hardcap

pub fn validate_fee_cap(_env: &Env, fee_bps: u32) -> Result<(), Error> {
    if fee_bps > MAX_FEE_BPS {
        return Err(Error::FeeExceedsHardcap);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cap is inclusive: exactly `MAX_FEE_BPS` is allowed, one more is not.
    #[test]
    fn fee_cap_boundaries() {
        let env = Env::default();
        assert_eq!(validate_fee_cap(&env, 0), Ok(()));
        assert_eq!(validate_fee_cap(&env, MAX_FEE_BPS), Ok(()));
        assert_eq!(
            validate_fee_cap(&env, MAX_FEE_BPS + 1),
            Err(Error::FeeExceedsHardcap)
        );
        assert_eq!(
            validate_fee_cap(&env, u32::MAX),
            Err(Error::FeeExceedsHardcap)
        );
    }
}
