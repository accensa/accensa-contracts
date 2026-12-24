//! Automated Revenue Sweeping to Yield Protocols (issue #479).
//!
//! Automatically sweep protocol fee revenue exceeding a base threshold into
//! whitelisted yield aggregators every 7 days.
//!
//! - [`SweepConfig`] sets the minimum reserve threshold that must stay liquid
//!   and the minimum elapsed duration between sweeps (defaulting to 7 days).
//! - [`is_sweep_due`] determines whether the timestamp interval has elapsed
//!   and whether liquid funds exceed the threshold.
//! - [`calculate_excess`] computes how much revenue is eligible for deployment.
//! - [`sweep_revenue`] executes the deployment using the existing strategy
//!   allocation system ([`strategies::rebalance`]), updating the last sweep
//!   timestamp and emitting [`RevenueSweptEvent`].

use soroban_sdk::{contractevent, contracttype, token, Address, Env, Vec};

use crate::{bump_ttl, require_admin, require_initialized, strategies, DataKey, Error};

/// Default sweep interval: 7 days in seconds (7 * 24 * 3600 = 604,800).
pub const DEFAULT_SWEEP_INTERVAL_SECS: u64 = 7 * 24 * 60 * 60;

/// Storage key for sweep configuration.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SweepDataKey {
    Config,
}

/// Configuration for automated revenue sweeping.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SweepConfig {
    /// Base liquid float threshold. Revenue exceeding this is swept.
    pub threshold: i128,
    /// Minimum interval in seconds between sweeps (default 7 days).
    pub sweep_interval: u64,
    /// Unix timestamp of the last executed sweep.
    pub last_sweep: u64,
}

/// Emitted when a revenue sweep is executed.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevenueSweptEvent {
    #[topic]
    pub timestamp: u64,
    pub swept_amount: i128,
    pub new_last_sweep: u64,
}

/// Configure automated sweeping. Callable only by admin.
pub fn set_sweep_config(env: &Env, threshold: i128, sweep_interval: u64) -> Result<(), Error> {
    require_admin(env);

    if threshold < 0 {
        return Err(Error::InvalidReserve);
    }
    if sweep_interval == 0 {
        return Err(Error::InvalidSchedule);
    }

    let last_sweep = get_sweep_config(env)
        .map(|c| c.last_sweep)
        .unwrap_or_else(|| env.ledger().timestamp());

    let config = SweepConfig {
        threshold,
        sweep_interval,
        last_sweep,
    };

    env.storage().instance().set(&SweepDataKey::Config, &config);
    Ok(())
}

/// Read the current sweep configuration, or `None` if unconfigured.
pub fn get_sweep_config(env: &Env) -> Option<SweepConfig> {
    env.storage().instance().get(&SweepDataKey::Config)
}

/// Tokens the treasury owes to vesting beneficiaries and must keep liquid.
///
/// This is the unclaimed part of every schedule (`total - claimed`), read from
/// the aggregate that [`crate::Treasury::add_schedule`] raises and every claim
/// lowers, so it moves in lockstep with the schedules themselves and is not a
/// separately configured number.
///
/// A schedule that has not started (or is still before its cliff) is counted
/// in full. `add_schedule` already refuses to create a schedule the balance
/// cannot back, so those tokens are committed from day one and a sweep must
/// not deploy them either; a sweep never has to guess how much of a schedule
/// will have vested by the time its beneficiary claims.
pub fn vesting_liability(env: &Env) -> i128 {
    env.storage()
        .instance()
        .get(&DataKey::TotalVestingAllocated)
        .unwrap_or(0)
}

/// Calculate current excess revenue above the configured base threshold.
///
/// The balance is first reduced by [`vesting_liability`], so tokens owed to
/// beneficiaries never count as revenue; the threshold is then applied to what
/// is left.
pub fn calculate_excess(env: &Env) -> Result<i128, Error> {
    let config = get_sweep_config(env).ok_or(Error::NotInitialized)?;
    let token_addr: Address = env
        .storage()
        .instance()
        .get(&DataKey::Token)
        .ok_or(Error::NotInitialized)?;

    let balance = token::Client::new(env, &token_addr).balance(&env.current_contract_address());
    let free = balance.saturating_sub(vesting_liability(env));
    let excess = free.saturating_sub(config.threshold);
    Ok(if excess > 0 { excess } else { 0 })
}

fn token_balance(env: &Env) -> Result<i128, Error> {
    let token_addr: Address = env
        .storage()
        .instance()
        .get(&DataKey::Token)
        .ok_or(Error::NotInitialized)?;
    Ok(token::Client::new(env, &token_addr).balance(&env.current_contract_address()))
}

/// Check whether an automated sweep is currently due.
pub fn is_sweep_due(env: &Env) -> Result<bool, Error> {
    let config = match get_sweep_config(env) {
        Some(c) => c,
        None => return Ok(false),
    };

    let now = env.ledger().timestamp();
    let due_time = now >= config.last_sweep.saturating_add(config.sweep_interval);
    let has_excess = calculate_excess(env)? > 0;

    Ok(due_time && has_excess)
}

/// Execute revenue sweeping into whitelisted yield aggregators.
///
/// Cron-compatible entrypoint: callable by anyone when a sweep is due.
pub fn sweep_revenue(env: &Env) -> Result<i128, Error> {
    require_initialized(env)?;

    let mut config = get_sweep_config(env).ok_or(Error::NotInitialized)?;
    let now = env.ledger().timestamp();

    if now < config.last_sweep.saturating_add(config.sweep_interval) {
        return Err(Error::NothingToDeploy);
    }

    let excess = calculate_excess(env)?;
    if excess <= 0 {
        return Err(Error::NothingToDeploy);
    }

    // Deploy only the excess into whitelisted yield strategies by weight.
    // This does NOT recall or rotate the whole portfolio — full rotation stays
    // restricted to the admin-only `rebalance_portfolio` path.
    let swept_amount = strategies::with_lock(env, || deploy_excess(env, excess))?;

    // `deploy_excess` splits the excess by the current allocation weights and
    // does not know about vesting. If it left less liquid than the vesting
    // liability, this sweep deployed funds a beneficiary can claim: revert it.
    let liquid = token_balance(env)?;
    if liquid < vesting_liability(env) {
        return Err(Error::InsufficientFloat);
    }

    config.last_sweep = now;
    env.storage().instance().set(&SweepDataKey::Config, &config);

    RevenueSweptEvent {
        timestamp: now,
        swept_amount,
        new_last_sweep: now,
    }
    .publish(env);

    Ok(swept_amount)
}

/// Deploy `amount` of excess revenue across the current whitelisted strategy
/// allocations by weight, without recalling or rotating any existing position.
/// Returns the total principal actually deployed.
fn deploy_excess(env: &Env, amount: i128) -> Result<i128, Error> {
    let allocs = strategies::allocations(env);
    if allocs.is_empty() {
        return Ok(0);
    }
    let mut weights: Vec<(Address, u32)> = Vec::new(env);
    for alloc in allocs.iter() {
        weights.push_back((alloc.strategy.clone(), alloc.weight_bps));
    }
    let shares = strategies::split_by_weights(env, amount, &weights)?;
    let mut total: i128 = 0;
    for pair in shares.iter() {
        let strategy = &pair.0;
        let share = pair.1;
        if share > 0 {
            deploy_to_strategy(env, strategy, share)?;
            total = total.checked_add(share).ok_or(Error::MathOverflow)?;
        }
    }
    Ok(total)
}

/// Transfer `amount` to `strategy`, book it as newly deployed principal, and
/// cue the strategy to start accruing. Mirrors [`strategies::deploy`] but is
/// reachable from the sweep entry point without rotating the portfolio.
fn deploy_to_strategy(env: &Env, strategy: &Address, amount: i128) -> Result<(), Error> {
    if !strategies::is_whitelisted(env, strategy) {
        return Err(Error::StrategyNotWhitelisted);
    }
    let mut alloc = strategies::allocation(env, strategy).ok_or(Error::StrategyNotAllocated)?;
    if amount <= 0 {
        return Err(Error::NothingToDeploy);
    }
    alloc.deployed = alloc
        .deployed
        .checked_add(amount)
        .ok_or(Error::MathOverflow)?;
    let key = DataKey::Allocation(strategy.clone());
    env.storage().persistent().set(&key, &alloc);
    bump_ttl(env, &key);

    let token_addr: Address = env
        .storage()
        .instance()
        .get(&DataKey::Token)
        .ok_or(Error::NotInitialized)?;
    let token = token::Client::new(env, &token_addr);
    let treasury = env.current_contract_address();
    let before = token.balance(&treasury);
    token.transfer(&treasury, strategy, &amount);
    if before - token.balance(&treasury) != amount {
        return Err(Error::StrategyUnderpaid);
    }
    strategies::StrategyClient::new(env, strategy).deposit(&amount);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{
        testutils::{Address as _, Events as _, Ledger},
        token::StellarAssetClient,
        Event as _,
    };

    struct TestHarness {
        env: Env,
        contract_id: Address,
        _admin: Address,
        token: Address,
    }

    fn setup() -> TestHarness {
        let env = Env::default();
        env.mock_all_auths();

        let admin = Address::generate(&env);
        let token_admin = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(token_admin);
        let token = sac.address();

        let contract_id = env.register(crate::Treasury, (admin.clone(), token.clone()));

        TestHarness {
            env,
            contract_id,
            _admin: admin,
            token,
        }
    }

    #[test]
    fn test_sweep_configuration_and_due_check() {
        let h = setup();
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &50_000);

        h.env.as_contract(&h.contract_id, || {
            assert!(get_sweep_config(&h.env).is_none());
            assert!(!is_sweep_due(&h.env).unwrap());

            // Set config: threshold 10_000, 7-day interval
            set_sweep_config(&h.env, 10_000, DEFAULT_SWEEP_INTERVAL_SECS).unwrap();
            let config = get_sweep_config(&h.env).unwrap();
            assert_eq!(config.threshold, 10_000);
            assert_eq!(config.sweep_interval, DEFAULT_SWEEP_INTERVAL_SECS);

            assert_eq!(calculate_excess(&h.env).unwrap(), 40_000);

            // Not due yet (0 seconds elapsed)
            assert!(!is_sweep_due(&h.env).unwrap());

            // Fast forward 7 days
            h.env
                .ledger()
                .set_timestamp(h.env.ledger().timestamp() + DEFAULT_SWEEP_INTERVAL_SECS);
            assert!(is_sweep_due(&h.env).unwrap());
        });
    }

    #[test]
    fn test_sweep_revenue_execution_and_timestamp_update() {
        let h = setup();
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &60_000);

        h.env.as_contract(&h.contract_id, || {
            set_sweep_config(&h.env, 20_000, DEFAULT_SWEEP_INTERVAL_SECS).unwrap();

            // Advance time by 7 days
            let sweep_time = h.env.ledger().timestamp() + DEFAULT_SWEEP_INTERVAL_SECS;
            h.env.ledger().set_timestamp(sweep_time);

            let token = token::Client::new(&h.env, &h.token);
            let before = token.balance(&h.contract_id);
            let swept = sweep_revenue(&h.env).unwrap();
            assert_eq!(swept, 0);
            // With no allocation configured the sweep is a stated no-op: no
            // token moves, though the sweep still counts as having run.
            assert_eq!(before - token.balance(&h.contract_id), swept);
            assert_eq!(before, 60_000);

            let config = get_sweep_config(&h.env).unwrap();
            assert_eq!(config.last_sweep, sweep_time);

            // Calling immediately again fails because interval has not elapsed
            let err = sweep_revenue(&h.env);
            assert_eq!(err, Err(Error::NothingToDeploy));
        });
    }

    #[soroban_sdk::contract]
    struct MockSweepStrategy;

    #[soroban_sdk::contractimpl]
    impl MockSweepStrategy {
        pub fn deposit(_env: Env, _amount: i128) {}

        pub fn withdraw(_env: Env, amount: i128) -> i128 {
            amount
        }
    }

    #[test]
    fn test_sweep_revenue_reports_actual_deployed_principal() {
        use soroban_sdk::{testutils::Events as _, Event};

        let h = setup();
        let strategy = h.env.register(MockSweepStrategy, ());
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &60_000);

        let treasury_client = crate::TreasuryClient::new(&h.env, &h.contract_id);
        treasury_client.whitelist_strategy(&strategy);
        let mut weights = soroban_sdk::Vec::new(&h.env);
        weights.push_back(crate::AllocationConfig {
            strategy: strategy.clone(),
            weight_bps: 10_000u32,
        });
        treasury_client.set_allocations(&weights);
        // Reserve 20% liquid, so 80% of 60_000 = 48_000 is deployed by rebalance.
        treasury_client.set_reserve_bps(&2_000u32);

        h.env.as_contract(&h.contract_id, || {
            set_sweep_config(&h.env, 20_000, DEFAULT_SWEEP_INTERVAL_SECS).unwrap();
            let sweep_time = h.env.ledger().timestamp() + DEFAULT_SWEEP_INTERVAL_SECS;
            h.env.ledger().set_timestamp(sweep_time);

            let token = token::Client::new(&h.env, &h.token);
            let balance_before = token.balance(&h.contract_id);
            let deployed_before = strategies::deployed_total(&h.env);
            let swept = sweep_revenue(&h.env).unwrap();
            let moved = balance_before - token.balance(&h.contract_id);
            let deployed_after = strategies::deployed_total(&h.env);
            let delta = deployed_after - deployed_before;

            // 60_000 held, 20_000 threshold, no vesting: the sweep deploys only
            // the 40_000 excess (not the 48_000 a full rebalance would deploy).
            assert_eq!(swept, 40_000);
            assert_eq!(swept, delta);
            assert_eq!(moved, 40_000, "the excess tokens must leave the treasury");
            assert_eq!(token.balance(&strategy), moved);

            let events = h.env.events().all().filter_by_contract(&h.contract_id);
            let expected = RevenueSweptEvent {
                timestamp: sweep_time,
                swept_amount: moved,
                new_last_sweep: sweep_time,
            }
            .to_xdr(&h.env, &h.contract_id);
            assert!(events.events().contains(&expected));
        });
    }

    /// Fund the treasury, register one fully-vested-by-sweep-time schedule and
    /// a single mock strategy holding the whole deployable balance.
    fn setup_with_vesting(
        balance: i128,
        vested_total: i128,
        reserve_bps: u32,
    ) -> (TestHarness, Address) {
        let h = setup();
        let strategy = h.env.register(MockSweepStrategy, ());
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &balance);

        let beneficiary = Address::generate(&h.env);
        let client = crate::TreasuryClient::new(&h.env, &h.contract_id);
        client.add_schedule(&beneficiary, &vested_total, &0u64, &0u64, &1_000u64);
        client.whitelist_strategy(&strategy);
        let mut weights = soroban_sdk::Vec::new(&h.env);
        weights.push_back(crate::AllocationConfig {
            strategy,
            weight_bps: 10_000u32,
        });
        client.set_allocations(&weights);
        client.set_reserve_bps(&reserve_bps);
        h.env.as_contract(&h.contract_id, || {
            set_sweep_config(&h.env, 5_000, DEFAULT_SWEEP_INTERVAL_SECS).unwrap();
        });
        h.env
            .ledger()
            .set_timestamp(h.env.ledger().timestamp() + DEFAULT_SWEEP_INTERVAL_SECS);
        (h, beneficiary)
    }

    #[test]
    fn test_excess_excludes_vesting_liability() {
        // 60_000 held, 30_000 owed to a beneficiary, 5_000 threshold:
        // only 25_000 is revenue.
        let (h, _) = setup_with_vesting(60_000, 30_000, 0);
        h.env.as_contract(&h.contract_id, || {
            assert_eq!(vesting_liability(&h.env), 30_000);
            assert_eq!(calculate_excess(&h.env).unwrap(), 25_000);
        });
    }

    #[test]
    fn test_excess_is_zero_when_balance_only_covers_liability() {
        let (h, _) = setup_with_vesting(30_000, 30_000, 0);
        h.env.as_contract(&h.contract_id, || {
            assert_eq!(calculate_excess(&h.env).unwrap(), 0);
            assert!(!is_sweep_due(&h.env).unwrap());
            assert_eq!(sweep_revenue(&h.env), Err(Error::NothingToDeploy));
        });
    }

    #[test]
    fn test_sweep_then_claim_vested_succeeds() {
        // Reserve 60% stays liquid: 36_000 >= the 30_000 owed.
        let (h, beneficiary) = setup_with_vesting(60_000, 30_000, 6_000);
        let swept = h
            .env
            .as_contract(&h.contract_id, || sweep_revenue(&h.env).unwrap());
        // 60_000 held, 30_000 owed, 5_000 threshold: only the 25_000 excess is
        // swept (a full rebalance would have deployed 24_000 by reserve).
        assert_eq!(swept, 25_000);

        // The schedule is fully vested by now; the claim must still pay out.
        let client = crate::TreasuryClient::new(&h.env, &h.contract_id);
        assert_eq!(client.claim_vested(&beneficiary), 30_000);
        let token = soroban_sdk::token::Client::new(&h.env, &h.token);
        assert_eq!(token.balance(&beneficiary), 30_000);
    }

    #[test]
    fn test_sweep_deploys_only_excess_and_preserves_vesting_liquidity() {
        // 60_000 held, 30_000 owed, 5_000 threshold: 25_000 is the excess.
        // Sweeping it must leave 35_000 liquid, comfortably above the 30_000
        // owed — unlike a full rebalance which would deploy everything and
        // strand the vesting liability.
        let (h, _) = setup_with_vesting(60_000, 30_000, 0);
        let result = h.env.as_contract(&h.contract_id, || sweep_revenue(&h.env));
        assert_eq!(result, Ok(25_000));
        let token = soroban_sdk::token::Client::new(&h.env, &h.token);
        assert_eq!(token.balance(&h.contract_id), 35_000);
        let liability = h
            .env
            .as_contract(&h.contract_id, || vesting_liability(&h.env));
        assert!(token.balance(&h.contract_id) >= liability);
    }

    #[test]
    fn test_unstarted_schedule_is_reserved_in_full() {
        let h = setup();
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &60_000);
        let beneficiary = Address::generate(&h.env);
        let client = crate::TreasuryClient::new(&h.env, &h.contract_id);
        // Starts a year from now: nothing has vested yet.
        client.add_schedule(&beneficiary, &30_000, &31_536_000u64, &0u64, &1_000u64);
        h.env.as_contract(&h.contract_id, || {
            set_sweep_config(&h.env, 5_000, DEFAULT_SWEEP_INTERVAL_SECS).unwrap();
            assert_eq!(calculate_excess(&h.env).unwrap(), 25_000);
        });
    }

    #[test]
    fn test_permissionless_sweep_does_not_rotate_portfolio() {
        let h = setup();
        let strategy = h.env.register(MockSweepStrategy, ());
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &60_000);

        let client = crate::TreasuryClient::new(&h.env, &h.contract_id);
        client.whitelist_strategy(&strategy);
        let mut weights = soroban_sdk::Vec::new(&h.env);
        weights.push_back(crate::AllocationConfig {
            strategy: strategy.clone(),
            weight_bps: 10_000u32,
        });
        client.set_allocations(&weights);

        h.env.as_contract(&h.contract_id, || {
            set_sweep_config(&h.env, 20_000, DEFAULT_SWEEP_INTERVAL_SECS).unwrap();
            let sweep_time = h.env.ledger().timestamp() + DEFAULT_SWEEP_INTERVAL_SECS;
            h.env.ledger().set_timestamp(sweep_time);

            let swept = sweep_revenue(&h.env).unwrap();
            assert_eq!(swept, 40_000);

            // The sweep publishes exactly one event (RevenueSweptEvent): it must
            // NOT publish PortfolioRebalancedEvent, the full-rotation marker
            // emitted only by the admin rebalance path.
            let events = h.env.events().all().filter_by_contract(&h.contract_id);
            assert_eq!(
                events.events().len(),
                1,
                "permissionless sweep must publish a single RevenueSweptEvent"
            );
            let expected = RevenueSweptEvent {
                timestamp: sweep_time,
                swept_amount: swept,
                new_last_sweep: sweep_time,
            }
            .to_xdr(&h.env, &h.contract_id);
            assert!(events.events().contains(&expected));
        });
    }

    #[test]
    #[should_panic]
    fn test_rebalance_portfolio_requires_admin() {
        let h = setup();
        let strategy = h.env.register(MockSweepStrategy, ());
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &60_000);
        let client = crate::TreasuryClient::new(&h.env, &h.contract_id);
        client.whitelist_strategy(&strategy);
        let mut weights = soroban_sdk::Vec::new(&h.env);
        weights.push_back(crate::AllocationConfig {
            strategy,
            weight_bps: 10_000u32,
        });
        client.set_allocations(&weights);
        client.set_reserve_bps(&0u32);

        // Non-admin is rejected by the host auth check.
        h.env.set_auths(&[]);
        client.rebalance_portfolio();
    }

    #[test]
    fn test_admin_rebalance_still_rotates() {
        let h = setup();
        let strategy = h.env.register(MockSweepStrategy, ());
        StellarAssetClient::new(&h.env, &h.token).mint(&h.contract_id, &60_000);

        let client = crate::TreasuryClient::new(&h.env, &h.contract_id);
        client.whitelist_strategy(&strategy);
        let mut weights = soroban_sdk::Vec::new(&h.env);
        weights.push_back(crate::AllocationConfig {
            strategy: strategy.clone(),
            weight_bps: 10_000u32,
        });
        client.set_allocations(&weights);
        client.set_reserve_bps(&0u32);

        // Admin rebalance rotates the portfolio (deploys everything with 0% reserve).
        let deployed_before = h
            .env
            .as_contract(&h.contract_id, || strategies::deployed_total(&h.env));
        let rotated = client.rebalance_portfolio();
        assert_eq!(rotated, 60_000);
        let deployed_after = h
            .env
            .as_contract(&h.contract_id, || strategies::deployed_total(&h.env));
        assert!(deployed_after > deployed_before);
    }
}
