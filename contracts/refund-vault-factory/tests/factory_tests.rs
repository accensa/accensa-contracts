#![cfg(test)]

//! Tests for `RefundVaultFactory` (issue #129).
//!
//! `deploy_vault` deploys real `refund_vault` wasm instances, so these tests
//! need the vault wasm built first — see the README's "Build and test"
//! section and `.github/workflows/ci.yml`, exactly like
//! `contracts/refund-vault/tests/integration_test.rs`. The vault wasm hash is
//! uploaded to the ledger once, then the factory rows deployments through
//! `deploy_v2`.

use accensa_common::{Error as CommonError, VaultInit};
use refund_policy_time::TimePolicy;
use refund_policy_vdf::VdfPolicy;
use refund_vault::RefundVaultClient;
use refund_vault_factory::{DataKey, Error, RefundVaultFactory, RefundVaultFactoryClient};
use soroban_sdk::{
    testutils::{Address as _, Events, Ledger},
    token::StellarAssetClient,
    vec, Address, BytesN, Env, IntoVal, Map, Symbol, Val, Vec,
};

mod vault_wasm {
    soroban_sdk::contractimport!(file = "../../target/wasm32v1-none/release/refund_vault.wasm");
}

const FLOAT: i128 = 1_000_000;

struct Ctx {
    env: Env,
    factory: RefundVaultFactoryClient<'static>,
    factory_id: Address,
    admin: Address,
    merchant: Address,
}

fn setup() -> Ctx {
    let env = Env::default();
    env.mock_all_auths();
    // The vault wasm (~139KB) costs ~108M CPU instructions to upload and
    // instantiate for verification, which exceeds the default 100M test
    // budget on its own. Raise the (test-only, modeled — not real RAM)
    // budget so deploy-based integration tests can run; on-chain budgets
    // are enforced by the network regardless. See also `.wasm-budget.json`.
    env.cost_estimate()
        .budget()
        .reset_limits(500_000_000, 500_000_000);

    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);

    let wasm_hash = env.deployer().upload_contract_wasm(vault_wasm::WASM);
    // Constructor-wired: the factory is fully initialized at deploy time.
    let factory_id = env.register(
        RefundVaultFactory,
        (admin.clone(), wasm_hash, None::<Address>, None::<Address>),
    );
    let factory = RefundVaultFactoryClient::new(&env, &factory_id);

    Ctx {
        env,
        factory,
        factory_id,
        admin,
        merchant,
    }
}

fn token_for(env: &Env, admin: &Address) -> Address {
    env.register_stellar_asset_contract_v2(admin.clone())
        .address()
}

fn vault_init(_env: &Env, merchant: &Address, token: &Address, window: u32) -> VaultInit {
    VaultInit {
        merchant: merchant.clone(),
        token: token.clone(),
        time_policy: None,
        vdf_policy: None,
        fee_bps: 0,
        fee_recipient: None,
        refund_window: window,
        deadline: 0,
        vdf_delay: 0,
    }
}

fn zero_wasm_hash(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[0u8; 32])
}

#[test]
fn deploy_vault_lands_on_deterministic_unique_addresses() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    let a = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    let b = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));

    assert_ne!(a, b, "each deployment must advance the salt counter");
    assert_eq!(factory.get_next_salt(), 2);
    assert_eq!(
        factory.get_vaults(),
        vec![&env, a.clone(), b.clone()],
        "deployed vaults are tracked for operator inspection"
    );
}

#[test]
fn two_merchants_get_distinct_salt_families() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let merchant_b = Address::generate(&env);
    let token = token_for(&env, &merchant);

    let a1 = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    let a2 = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    let b1 = factory.deploy_vault(&vault_init(&env, &merchant_b, &token, 100));

    assert_ne!(a1, b1);
    assert_ne!(a2, b1);
    assert_ne!(a1, a2);
}

#[test]
fn custom_salt_yields_deterministic_derived_address() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    let salt = BytesN::from_array(&env, &[0x42; 32]);
    let expected = factory.compute_vault_address(&salt);

    let a = factory.create_vault(
        &vault_init(&env, &merchant, &token, 100),
        &Some(salt.clone()),
    );
    assert_eq!(
        a, expected,
        "custom salt must reproduce the derived address"
    );
    assert_eq!(
        factory.compute_vault_address(&salt),
        expected,
        "the derived address is deterministic"
    );
}

#[test]
fn reused_custom_salt_reverts_with_salt_collision() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    let salt = BytesN::from_array(&env, &[0x7f; 32]);
    factory.create_vault(
        &vault_init(&env, &merchant, &token, 100),
        &Some(salt.clone()),
    );

    assert_eq!(
        factory.try_create_vault(&vault_init(&env, &merchant, &token, 100), &Some(salt)),
        Err(Ok(Error::SaltCollision))
    );
}

#[test]
fn custom_salt_is_distinct_from_counter_family() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    let custom = factory.create_vault(
        &vault_init(&env, &merchant, &token, 100),
        &Some(BytesN::from_array(&env, &[0x11; 32])),
    );
    let counted = factory.create_vault(&vault_init(&env, &merchant, &token, 100), &None);

    assert_ne!(
        custom, counted,
        "custom salt must not alias the counter family"
    );
}

#[test]
fn deploy_for_participants_lands_on_predict_address() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    let buyer = Address::generate(&env);

    let expected = factory.predict_address(&buyer, &merchant);
    let vault = factory.deploy_for_participants(&vault_init(&env, &merchant, &token, 100), &buyer);

    assert_eq!(
        vault, expected,
        "deploy_for_participants must land on predict_address"
    );
    assert_eq!(
        factory.predict_address(&buyer, &merchant),
        expected,
        "predict_address is deterministic"
    );
}

#[test]
fn reused_participant_pair_reverts_with_salt_collision() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    let buyer = Address::generate(&env);

    factory.deploy_for_participants(&vault_init(&env, &merchant, &token, 100), &buyer);

    assert_eq!(
        factory.try_deploy_for_participants(&vault_init(&env, &merchant, &token, 100), &buyer),
        Err(Ok(Error::SaltCollision))
    );
}

#[test]
fn distinct_participants_get_distinct_vaults() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    let buyer_a = Address::generate(&env);
    let buyer_b = Address::generate(&env);

    let a = factory.deploy_for_participants(&vault_init(&env, &merchant, &token, 100), &buyer_a);
    let b = factory.deploy_for_participants(&vault_init(&env, &merchant, &token, 100), &buyer_b);

    assert_ne!(a, b, "different buyers must mint different vault addresses");
    assert_ne!(
        factory.predict_address(&buyer_a, &merchant),
        factory.predict_address(&buyer_b, &merchant)
    );
}

#[test]
fn predict_address_is_distinct_from_counter_family() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    let buyer = Address::generate(&env);

    let predicted = factory.predict_address(&buyer, &merchant);
    let counted = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));

    assert_ne!(
        predicted, counted,
        "participant-keyed salts must not alias the counter family"
    );
}

#[test]
fn factory_defaults_wire_policies_when_merchant_leaves_them_unset() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let time_id = env.register(TimePolicy, ());
    let vdf_id = env.register(VdfPolicy, ());
    factory.set_time_policy_contract(&Some(time_id.clone()));
    factory.set_vdf_policy_contract(&Some(vdf_id.clone()));

    let token = token_for(&env, &merchant);
    let vault = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    let client = RefundVaultClient::new(&env, &vault);

    // The factory's global policies are shared with the new vault.
    assert_eq!(client.get_time_policy_contract(), Some(time_id));
    assert_eq!(client.get_vdf_policy_contract(), Some(vdf_id));

    // Factory admin and vault merchant are distinct roles.
    assert_eq!(client.get_admin(), merchant.clone());
    assert_eq!(client.get_refund_window(), 100);
}

#[test]
fn merchant_requested_policy_wins_over_factory_default() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let default_time = env.register(TimePolicy, ());
    let merchant_time = env.register(TimePolicy, ());
    factory.set_time_policy_contract(&Some(default_time));

    let token = token_for(&env, &merchant);
    let mut init = vault_init(&env, &merchant, &token, 100);
    init.time_policy = Some(merchant_time.clone());

    let vault = factory.deploy_vault(&init);
    let client = RefundVaultClient::new(&env, &vault);
    assert_eq!(client.get_time_policy_contract(), Some(merchant_time));
}

#[cfg(any())]
fn not_initialized_state_is_unreachable_with_constructor() {}

#[test]
fn double_initialization_fails() {
    let Ctx {
        env,
        factory,
        admin,
        ..
    } = setup();
    let wasm_hash = env.deployer().upload_contract_wasm(vault_wasm::WASM);

    assert_eq!(
        factory.try_initialize(&admin, &wasm_hash, &None, &None),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn rotations_require_admin_and_reject_zero_wasm() {
    let Ctx {
        env,
        factory,
        admin,
        ..
    } = setup();

    // Non-admin calls are rejected.
    env.set_auths(&[]);
    assert!(factory.try_set_time_policy_contract(&None).is_err());
    assert!(factory.try_set_vdf_policy_contract(&None).is_err());
    assert!(factory.try_set_vault_wasm(&zero_wasm_hash(&env)).is_err());
    env.mock_all_auths();

    // Admin may clear the policy defaults...
    factory.set_time_policy_contract(&None);
    factory.set_vdf_policy_contract(&None);
    assert_eq!(factory.get_time_policy_contract(), None);
    assert_eq!(factory.get_vdf_policy_contract(), None);

    // ...but never the wasm hash, and never to zeros.
    assert_eq!(
        factory.try_set_vault_wasm(&zero_wasm_hash(&env)),
        Err(Ok(Error::InvalidWasmHash))
    );

    let wasm_hash = env.deployer().upload_contract_wasm(vault_wasm::WASM);
    factory.set_vault_wasm(&wasm_hash);
    assert_eq!(factory.get_vault_wasm(), Some(wasm_hash));
    let _ = admin;
}

#[test]
fn vault_deployed_event_carries_merchant_topic() {
    let Ctx {
        env,
        factory,
        factory_id,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    let vault = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));

    let mut data = Map::new(&env);
    data.set(Symbol::new(&env, "vault"), vault.clone());
    let expected: Vec<(Address, Vec<Val>, Val)> = vec![
        &env,
        (
            factory_id.clone(),
            vec![
                &env,
                Symbol::new(&env, "vault_deployed_event").into_val(&env),
                merchant.clone().into_val(&env),
            ],
            data.into_val(&env),
        ),
    ];
    assert_eq!(env.events().all(), expected);
}

#[test]
fn deployed_vault_honors_window_via_factory_time_policy() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let time_id = env.register(TimePolicy, ());
    factory.set_time_policy_contract(&Some(time_id));

    let token = token_for(&env, &merchant);
    StellarAssetClient::new(&env, &token).mint(&merchant, &FLOAT);

    let vault = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    let client = RefundVaultClient::new(&env, &vault);

    client.deposit(&merchant, &FLOAT, &None);
    let payment_ref = BytesN::from_array(&env, &[9u8; 32]);
    let buyer = Address::generate(&env);

    // Scroll inside the active window: the factory-wired time policy
    // evaluates this claim exactly as a directly-deployed vault would.
    env.ledger().with_mut(|li| {
        li.sequence_number = 50;
        li.timestamp = 50;
    });
    client.refund(&payment_ref, &buyer, &100_000, &0, &100_000, &None, &0);
    assert!(client.get_refund(&payment_ref).is_some());
}

#[test]
fn deployed_vault_refuses_when_time_policy_unconfigured() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    StellarAssetClient::new(&env, &token).mint(&merchant, &FLOAT);

    // Active window gate, factory has no global time policy either: the vault
    // accepts the deployment but fails the claim closed with #317.
    let vault = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    let client = RefundVaultClient::new(&env, &vault);

    client.deposit(&merchant, &FLOAT, &None);
    let payment_ref = BytesN::from_array(&env, &[9u8; 32]);
    let buyer = Address::generate(&env);
    assert_eq!(
        client.try_refund(&payment_ref, &buyer, &100_000, &0, &100_000, &None, &0),
        Err(Ok(CommonError::PolicyContractsNotConfigured))
    );
}

// ── Fee hardcap (issue #562) ─────────────────────────────────────────────

#[test]
fn fee_bps_at_the_hardcap_is_accepted() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    let mut init = vault_init(&env, &merchant, &token, 100);
    init.fee_bps = 500;
    let vault = factory.create_vault(&init, &None);

    assert!(
        factory.get_vaults().contains(&vault),
        "a vault priced exactly at the 500 bp cap must be tracked"
    );
    assert_eq!(
        RefundVaultClient::new(&env, &vault).get_fee_bps(),
        500,
        "the inclusive boundary value must reach the vault"
    );
}

#[test]
fn fee_bps_above_the_hardcap_is_rejected_without_mutating_factory_state() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    // Establish non-zero baseline state so "unchanged" is meaningful.
    factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    let counter_before = factory.get_next_salt();
    let vaults_before = factory.get_vaults();
    let tvl_before = factory.get_tvl(&token);

    let mut init = vault_init(&env, &merchant, &token, 100);
    init.fee_bps = 501;
    assert_eq!(
        factory.try_create_vault(&init, &None),
        Err(Ok(Error::FeeExceedsHardcap))
    );

    assert_eq!(
        factory.get_next_salt(),
        counter_before,
        "a rejected deployment must not advance the salt counter"
    );
    assert_eq!(
        factory.get_vaults(),
        vaults_before,
        "a rejected deployment must not be tracked"
    );
    assert_eq!(
        factory.get_tvl(&token),
        tvl_before,
        "a rejected deployment must not change protocol TVL"
    );
}

// ── Protocol TVL (issue #464) ────────────────────────────────────────────

#[test]
fn get_tvl_is_zero_for_an_empty_factory() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    assert_eq!(factory.get_tvl(&token), 0);
}

#[test]
fn get_tvl_sums_balances_of_multiple_funded_vaults() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    let sac = StellarAssetClient::new(&env, &token);

    let a = factory.deploy_vault(&vault_init(&env, &merchant, &token, 0));
    let b = factory.deploy_vault(&vault_init(&env, &merchant, &token, 0));
    // Deployed but unfunded: must contribute nothing to the total.
    let _c = factory.deploy_vault(&vault_init(&env, &merchant, &token, 0));

    sac.mint(&a, &400_000);
    sac.mint(&b, &600_000);

    assert_eq!(factory.get_tvl(&token), 1_000_000);
}

#[test]
fn get_tvl_only_counts_the_queried_asset() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let usdc = token_for(&env, &merchant);
    let other = token_for(&env, &Address::generate(&env));

    let vault = factory.deploy_vault(&vault_init(&env, &merchant, &usdc, 0));
    StellarAssetClient::new(&env, &usdc).mint(&vault, &250_000);

    assert_eq!(factory.get_tvl(&usdc), 250_000);
    assert_eq!(
        factory.get_tvl(&other),
        0,
        "an asset no vault holds must not be counted"
    );
}

#[test]
fn get_tvl_drops_by_the_refunded_amount() {
    let Ctx {
        env,
        factory,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);
    StellarAssetClient::new(&env, &token).mint(&merchant, &FLOAT);

    let vault = factory.deploy_vault(&vault_init(&env, &merchant, &token, 0));
    let client = RefundVaultClient::new(&env, &vault);
    client.deposit(&merchant, &FLOAT, &None);
    assert_eq!(factory.get_tvl(&token), FLOAT);

    let buyer = Address::generate(&env);
    let payment_ref = BytesN::from_array(&env, &[5u8; 32]);
    client.refund(&payment_ref, &buyer, &100_000, &0, &100_000, &None, &0);

    assert_eq!(factory.get_tvl(&token), FLOAT - 100_000);
}

// ── Index-keyed vault registry & pagination (issue #1063) ──────────────────

#[test]
fn index_keyed_registry_tracks_and_paginates_sixty_vaults() {
    let Ctx {
        env,
        factory,
        factory_id,
        merchant,
        ..
    } = setup();
    let token = token_for(&env, &merchant);

    const SEEDED: u32 = 60;
    let mut expected = Vec::new(&env);
    for _ in 0..SEEDED {
        expected.push_back(Address::generate(&env));
    }
    env.as_contract(&factory_id, || {
        for index in 0..SEEDED {
            env.storage()
                .persistent()
                .set(&DataKey::Vault(index), &expected.get(index).unwrap());
        }
        env.storage()
            .persistent()
            .set(&DataKey::VaultCount, &SEEDED);
    });

    assert_eq!(factory.get_vaults(), expected);

    let first = factory.get_vaults_paginated(&0, &10);
    assert_eq!(first.len(), 10);
    assert_eq!(first.get(0).unwrap(), expected.get(0).unwrap());
    assert_eq!(first.get(9).unwrap(), expected.get(9).unwrap());

    let last = factory.get_vaults_paginated(&50, &20);
    assert_eq!(last.len(), 10);
    assert_eq!(last.get(0).unwrap(), expected.get(50).unwrap());
    assert_eq!(last.get(9).unwrap(), expected.get(59).unwrap());

    assert_eq!(factory.get_vaults_paginated(&60, &10).len(), 0);
    assert_eq!(factory.get_vaults_paginated(&0, &0).len(), 0);

    // A fresh deployment appends at the next index in O(1).
    let vault = factory.deploy_vault(&vault_init(&env, &merchant, &token, 100));
    assert_eq!(factory.get_vaults().len(), 61);
    assert_eq!(
        factory.get_vaults_paginated(&60, &10),
        vec![&env, vault.clone()]
    );
    assert_eq!(factory.get_tvl(&token), 0);
}

// ── initialize alias tests (issue #591) ──────────────────────────────────────

mod initialize_alias {
    use super::*;
    use soroban_sdk::{contract, contractimpl};

    #[contract]
    pub struct FreshFactory;

    #[contractimpl]
    impl FreshFactory {
        pub fn initialize(
            env: Env,
            admin: Address,
            vault_wasm_hash: BytesN<32>,
            time_policy: Option<Address>,
            vdf_policy: Option<Address>,
        ) -> Result<(), Error> {
            RefundVaultFactory::initialize(env, admin, vault_wasm_hash, time_policy, vdf_policy)
        }

        pub fn get_admin(env: Env) -> Option<Address> {
            RefundVaultFactory::get_admin(env)
        }

        pub fn get_vault_wasm(env: Env) -> Option<BytesN<32>> {
            RefundVaultFactory::get_vault_wasm(env)
        }

        pub fn get_time_policy_contract(env: Env) -> Option<Address> {
            RefundVaultFactory::get_time_policy_contract(env)
        }

        pub fn get_vdf_policy_contract(env: Env) -> Option<Address> {
            RefundVaultFactory::get_vdf_policy_contract(env)
        }

        pub fn get_next_salt(env: Env) -> u128 {
            RefundVaultFactory::get_next_salt(env)
        }
    }

    fn fresh_factory(
        env: &Env,
    ) -> (
        RefundVaultFactoryClient<'static>,
        Address,
        BytesN<32>,
        Option<Address>,
        Option<Address>,
    ) {
        let admin = Address::generate(env);
        let wasm_hash = BytesN::from_array(env, &[42u8; 32]);
        let time_policy = Some(Address::generate(env));
        let vdf_policy = Some(Address::generate(env));
        let factory_id = env.register(FreshFactory, ());
        let client = RefundVaultFactoryClient::new(env, &factory_id);
        (client, admin, wasm_hash, time_policy, vdf_policy)
    }

    #[test]
    fn initialize_alias_succeeds_and_matches_constructor_state() {
        let env = Env::default();
        env.mock_all_auths();
        env.cost_estimate()
            .budget()
            .reset_limits(500_000_000, 500_000_000);

        let (client, admin, wasm_hash, time_policy, vdf_policy) = fresh_factory(&env);

        // Before initialize, stored keys are empty.
        assert_eq!(client.get_admin(), None);
        assert_eq!(client.get_vault_wasm(), None);
        assert_eq!(client.get_time_policy_contract(), None);
        assert_eq!(client.get_vdf_policy_contract(), None);

        // Initialize alias succeeds.
        client.initialize(&admin, &wasm_hash, &time_policy, &vdf_policy);

        // State matches initialized values.
        assert_eq!(client.get_admin(), Some(admin.clone()));
        assert_eq!(client.get_vault_wasm(), Some(wasm_hash.clone()));
        assert_eq!(client.get_time_policy_contract(), time_policy.clone());
        assert_eq!(client.get_vdf_policy_contract(), vdf_policy.clone());

        // And matches a constructor-derived instance with identical inputs.
        let constructor_factory_id = env.register(
            RefundVaultFactory,
            (
                admin.clone(),
                wasm_hash.clone(),
                time_policy.clone(),
                vdf_policy.clone(),
            ),
        );
        let constructor_client = RefundVaultFactoryClient::new(&env, &constructor_factory_id);
        assert_eq!(client.get_admin(), constructor_client.get_admin());
        assert_eq!(client.get_vault_wasm(), constructor_client.get_vault_wasm());
        assert_eq!(
            client.get_time_policy_contract(),
            constructor_client.get_time_policy_contract()
        );
        assert_eq!(
            client.get_vdf_policy_contract(),
            constructor_client.get_vdf_policy_contract()
        );
        assert_eq!(client.get_next_salt(), constructor_client.get_next_salt());
    }

    #[test]
    fn initialize_alias_double_init_reverts_and_preserves_state() {
        let env = Env::default();
        env.mock_all_auths();
        env.cost_estimate()
            .budget()
            .reset_limits(500_000_000, 500_000_000);

        let (client, admin, wasm_hash, time_policy, vdf_policy) = fresh_factory(&env);

        client.initialize(&admin, &wasm_hash, &time_policy, &vdf_policy);

        // Attempting to re-initialize with different parameters reverts with AlreadyInitialized.
        let other_admin = Address::generate(&env);
        let other_wasm_hash = BytesN::from_array(&env, &[99u8; 32]);
        let other_time = Some(Address::generate(&env));
        let other_vdf = Some(Address::generate(&env));

        assert_eq!(
            client.try_initialize(&other_admin, &other_wasm_hash, &other_time, &other_vdf,),
            Err(Ok(Error::AlreadyInitialized))
        );

        // Stored values remain completely untouched by the reverted second call.
        assert_eq!(client.get_admin(), Some(admin));
        assert_eq!(client.get_vault_wasm(), Some(wasm_hash));
        assert_eq!(client.get_time_policy_contract(), time_policy);
        assert_eq!(client.get_vdf_policy_contract(), vdf_policy);
    }

    #[test]
    fn initialize_alias_denies_call_without_admin_auth_under_recording_auth() {
        let env = Env::default();
        env.cost_estimate()
            .budget()
            .reset_limits(500_000_000, 500_000_000);

        // Enforce recording auth without admin auth.
        env.set_auths(&[]);

        let (client, admin, wasm_hash, time_policy, vdf_policy) = fresh_factory(&env);

        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = client.initialize(&admin, &wasm_hash, &time_policy, &vdf_policy);
        }));
        assert!(
            res.is_err(),
            "calling initialize without admin authorization must be denied"
        );
    }
}
