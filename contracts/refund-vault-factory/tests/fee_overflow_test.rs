#![cfg(test)]

//! Tests for checked fee extraction in the refund vault factory (issue #1050).

use refund_vault_factory::{fee::extract_fee, Error};
use soroban_sdk::Env;

#[test]
fn extract_fee_preserves_tier_mappings() {
    let env = Env::default();
    assert_eq!(extract_fee(&env, 10_000, 1), Ok(300));
    assert_eq!(extract_fee(&env, 10_000, 2), Ok(200));
    assert_eq!(extract_fee(&env, 10_000, 3), Ok(100));
    assert_eq!(extract_fee(&env, 10_000, 99), Ok(500));
}

#[test]
fn extract_fee_rejects_overflow_instead_of_wrapping() {
    let env = Env::default();
    // `i128::MAX * fee_bps` overflows the intermediate product for every tier.
    assert_eq!(extract_fee(&env, i128::MAX, 1), Err(Error::MathOverflow));
    assert_eq!(extract_fee(&env, i128::MAX, 2), Err(Error::MathOverflow));
    assert_eq!(extract_fee(&env, i128::MAX, 3), Err(Error::MathOverflow));
    assert_eq!(extract_fee(&env, i128::MAX, 0), Err(Error::MathOverflow));
    // The boundary where the raw product would still fit is accepted.
    assert_eq!(
        extract_fee(&env, i128::MAX / 500, 0),
        Ok((i128::MAX / 500) * 500 / 10_000)
    );
}
