//! Quadratic voting weight calculation and proposal tallying.
//!
//! Voting power is calculated as the integer square root of deposited
//! governance tokens (`sqrt(deposit)`), preventing single-whale
//! domination in protocol decision making.

use soroban_sdk::{Address, Env};

use crate::math::isqrt_i128;
use crate::DataKey;

/// Calculate the quadratic voting weight for a member based on their
/// deposited governance tokens.
///
/// Returns `sqrt(deposit)` where `deposit` is the stored token balance
/// for the member. Returns `0` if the member is not registered.
pub fn quadratic_weight(env: &Env, member: &Address) -> u64 {
    let deposit: i128 = env
        .storage()
        .persistent()
        .get(&DataKey::MemberDeposit(member.clone()))
        .unwrap_or(0i128);
    if deposit <= 0 {
        return 0;
    }
    // Escrowed, time-weighted voting power (issue #438) is added to the input
    // of the formula, not to the formula. Without a lock it is zero, so a
    // member's weight is exactly what it was.
    let escrow = i128::from(crate::vetoken::voting_power(env, member));
    let total = deposit.saturating_add(escrow);
    match isqrt_i128(total) {
        Ok(root) => u64::try_from(root).unwrap_or(u64::MAX),
        Err(_) => 0,
    }
}

/// Accumulate quadratic voting weight into a proposal tally.
///
/// Called by every voting path so yes and no tallies always update the same
/// way. Adds `weight` to either the proposal's `yes_weight` or `no_weight`.
pub fn accumulate_quadratic_weight(proposal: &mut crate::Proposal, weight: u64, support: bool) {
    if support {
        proposal.yes_weight = proposal.yes_weight.saturating_add(weight);
    } else {
        proposal.no_weight = proposal.no_weight.saturating_add(weight);
    }
}

/// Register a member's deposit for quadratic voting.
///
/// Must be called during initialization or by an authorized admin.
/// The deposit amount determines the member's voting power as `sqrt(deposit)`.
pub fn register_deposit(env: &Env, member: &Address, deposit: i128) {
    env.storage()
        .persistent()
        .set(&DataKey::MemberDeposit(member.clone()), &deposit);
}

/// Read-only: get a member's raw deposit amount.
// Not yet called by the contract.
#[allow(dead_code)]
pub fn get_deposit(env: &Env, member: &Address) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::MemberDeposit(member.clone()))
        .unwrap_or(0i128)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Env};

    /// Storage is only reachable from inside a contract: register a
    /// one-member governance instance to run the helpers against.
    fn setup() -> (Env, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let founder = Address::generate(&env);
        let members = soroban_sdk::Vec::from_array(&env, [founder]);
        let deposits = soroban_sdk::Vec::from_array(&env, [1i128]);
        let id = env.register(crate::Governance, (members, deposits, 10_000u32, 100u32));
        (env, id)
    }

    #[test]
    fn test_quadratic_weight_basic() {
        let (env, id) = setup();
        let member = Address::generate(&env);
        env.as_contract(&id, || {
            // Deposit 100 tokens -> weight = sqrt(100) = 10
            register_deposit(&env, &member, 100);
            assert_eq!(quadratic_weight(&env, &member), 10);

            // Deposit 25 tokens -> weight = sqrt(25) = 5
            register_deposit(&env, &member, 25);
            assert_eq!(quadratic_weight(&env, &member), 5);
        });
    }

    #[test]
    fn test_quadratic_weight_large_deposits() {
        let (env, id) = setup();
        let member = Address::generate(&env);
        env.as_contract(&id, || {
            // 10 tokens with 7 decimal places = 100_000_000 units -> sqrt = 10_000
            register_deposit(&env, &member, 10_0000000);
            assert_eq!(quadratic_weight(&env, &member), 10_000);
        });
    }

    #[test]
    fn test_quadratic_weight_full_i128_precision() {
        let (env, id) = setup();
        let member = Address::generate(&env);
        env.as_contract(&id, || {
            // 1e30 stroops (a large token supply above u64::MAX): sqrt = 1e15
            register_deposit(&env, &member, 1_000_000_000_000_000_000_000_000_000_000i128);
            assert_eq!(quadratic_weight(&env, &member), 1_000_000_000_000_000);
        });
    }
}
