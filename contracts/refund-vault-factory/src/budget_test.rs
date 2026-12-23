#![cfg(all(test, feature = "budget-assert"))]

//! Tier A budget assertions for `refund-vault-factory`, using Tollcraft's
//! `soroban-budget-assert` `#[budget_cpu_lt(N)]` macro.
//!
//! Each attribute is a local WASM-mode CPU-estimate gate: the test fails if the
//! invocation's measured CPU instruction count exceeds `N`. `N` is the committed
//! failure threshold = `measured_baseline * 1.15` (the 15% tolerance defined in
//! `budget.toml`). The measured baselines live in `docs/BENCHMARKS.md`; update
//! them deliberately after re-measuring, never automatically.
//!
//! Three paths are gated here, all called by every merchant onboarding flow:
//! - `create_vault` — deploys a new vault and appends it to the `KEY_VAULTS` vector
//! - `deploy_for_participants` — deploys a vault for an escrow between buyer and merchant
//! - `get_vaults` — returns the whole `KEY_VAULTS` vector to the caller
//!
//! Because `KEY_VAULTS` only grows, `get_vaults` cost rises with the factory's
//! lifetime usage, so a ceiling measured on an empty factory says nothing about
//! mainnet. Each function is measured at two seed sizes (50 and 200 vaults) so
//! the growth slope is visible.
//!
//! The contracts must be compiled to WASM first:
//! `cargo build -p refund-vault-factory --target wasm32v1-none --release`

// The crate is `#![no_std]`, so `std` is not automatically in scope even in
// unit tests. The `budget_cpu_lt` expansion references `std::env::var`,
// `std::fs::read_to_string`, `String`, `format!` and `.to_string()`, and this
// file's own helper uses `std::fs`/`std::vec::Vec`; bring `std` in explicitly.
extern crate std;
use std::format;
use std::string::{String, ToString};

use super::*;
use accensa_common::VaultInit;
use budget_macros::budget_cpu_lt;
use soroban_sdk::{testutils::Address as _, Address, Bytes, Env};

fn load_wasm(env: &Env, path: &str) -> Bytes {
    let buf = std::fs::read(path).expect(
        "contract wasm not found; run `cargo build -p refund-vault-factory \
         --target wasm32v1-none --release` before the budget tests",
    );
    Bytes::from_slice(env, &buf)
}

/// Deploys the real `refund-vault-factory` WASM and initializes it with a
/// vault WASM hash so that `create_vault` and `deploy_for_participants` can
/// actually deploy vault instances.
fn setup_factory(env: &Env) -> RefundVaultFactoryClient<'static> {
    let vault_wasm = load_wasm(env, "../../target/wasm32v1-none/release/refund_vault.wasm");
    let factory_wasm =
        std::fs::read("../../target/wasm32v1-none/release/refund_vault_factory.wasm")
            .expect("factory wasm not found; build it before the budget tests");

    // Disable invocation resource limits so the harness overhead (WASM uploads,
    // initialization writes) doesn't fail the test. The gates this file is
    // actually responsible for are the `budget_cpu_lt` CPU assertions.
    env.cost_estimate().disable_resource_limits();

    #[allow(deprecated)]
    let vault_wasm_hash = env.deployer().upload_contract_wasm(vault_wasm);
    // The constructor's `admin.require_auth()` is not the root invocation here.
    env.mock_all_auths_allowing_non_root_auth();
    let admin = Address::generate(env);
    // The factory has a constructor, so it must be registered with its
    // arguments; registering without them fails with `MismatchingParameterLen`.
    let factory_id = env.register(
        factory_wasm.as_slice(),
        (admin, vault_wasm_hash, None::<Address>, None::<Address>),
    );
    let client = RefundVaultFactoryClient::new(env, &factory_id);
    client
}

/// Seeds the factory's index-keyed vault registry with `count` dummy addresses
/// so that `get_vaults` measures the cost of reading a non-empty list. Also
/// increments the salt counter so subsequent `create_vault` calls don't collide.
fn seed_vaults(env: &Env, client: &RefundVaultFactoryClient<'static>, count: usize) {
    // The registry lives in the factory contract's storage, so the writes must
    // run in the factory's context.
    env.as_contract(&client.address, || {
        for i in 0..count {
            let dummy = Address::generate(env);
            // Use internal storage access to populate the registry without deploying
            // actual vaults (which would be slow and unnecessary for this test).
            let index = i as u32;
            env.storage()
                .persistent()
                .set(&super::DataKey::Vault(index), &dummy);
            env.storage()
                .persistent()
                .set(&super::DataKey::VaultCount, &(index + 1));
            // Bump the salt counter too so create_vault doesn't reuse salts.
            env.storage()
                .persistent()
                .set(&super::KEY_NEXT_SALT, &(i as u128 + 1));
        }
    });
}

fn make_vault_init(env: &Env, merchant: &Address) -> VaultInit {
    VaultInit {
        merchant: merchant.clone(),
        token: Address::generate(env),
        time_policy: None,
        vdf_policy: None,
        fee_bps: 50,
        fee_recipient: Some(merchant.clone()),
        refund_window: 86400,
        deadline: 1_000_000,
        vdf_delay: 100,
    }
}

// ============================================================================
// Budget assertion tests
// ============================================================================
// Ceilings below are measured, not guessed. Run recorded 2026-12-21:
// `soroban-sdk` 29.0.1, rustc 1.100.1, `refund_vault.wasm` and
// `refund_vault_factory.wasm` built with
// `cargo build --locked -p refund-vault -p refund-vault-factory --target wasm32v1-none --release`,
// then `cargo test --locked --features budget-assert --lib budget_` with every
// limit temporarily set to 1 so each failure reported the measured CPU cost.
// Each ceiling is `ceil(measured * 1.15)` (the 15% headroom rule in `budget.toml`).
// The setup used to hit the budget limits because the factory was registered
// without its constructor arguments and the seed writes ran outside the
// factory's contract context; both are fixed in `setup_factory`/`seed_vaults`.
// To re-measure, repeat the steps above and update each number together with
// its "Measured" comment; never raise a ceiling without a new measurement.

// Measured 2,924,908 CPU instructions; ceiling = ceil(2,924,908 * 1.15) = 3,363,645.
#[test]
#[budget_cpu_lt(3363645)]
fn budget_create_vault_empty_factory() {
    let env = Env::default();
    let client = setup_factory(&env);
    let merchant = Address::generate(&env);
    let init = make_vault_init(&env, &merchant);
    env.cost_estimate().budget().reset_unlimited();
    client.create_vault(&init, &None);
}

// Measured 3,092,650 CPU instructions; ceiling = ceil(3,092,650 * 1.15) = 3,556,548.
#[test]
#[budget_cpu_lt(3556548)]
fn budget_create_vault_50_vaults() {
    let env = Env::default();
    let client = setup_factory(&env);
    seed_vaults(&env, &client, 50);
    let merchant = Address::generate(&env);
    let init = make_vault_init(&env, &merchant);
    env.cost_estimate().budget().reset_unlimited();
    client.create_vault(&init, &None);
}

// Measured 3,522,123 CPU instructions; ceiling = ceil(3,522,123 * 1.15) = 4,050,442.
#[test]
#[budget_cpu_lt(4050442)]
fn budget_create_vault_200_vaults() {
    let env = Env::default();
    let client = setup_factory(&env);
    seed_vaults(&env, &client, 200);
    let merchant = Address::generate(&env);
    let init = make_vault_init(&env, &merchant);
    env.cost_estimate().budget().reset_unlimited();
    client.create_vault(&init, &None);
}

// Measured 2,958,737 CPU instructions; ceiling = ceil(2,958,737 * 1.15) = 3,402,548.
#[test]
#[budget_cpu_lt(3402548)]
fn budget_deploy_for_participants_empty() {
    let env = Env::default();
    let client = setup_factory(&env);
    let merchant = Address::generate(&env);
    let buyer = Address::generate(&env);
    let init = make_vault_init(&env, &merchant);
    env.cost_estimate().budget().reset_unlimited();
    client.deploy_for_participants(&init, &buyer);
}

// Measured 5,148,132 CPU instructions; ceiling = ceil(5,148,132 * 1.15) = 5,920,352.
#[test]
#[budget_cpu_lt(5920352)]
fn budget_deploy_for_participants_50_vaults() {
    let env = Env::default();
    let client = setup_factory(&env);
    seed_vaults(&env, &client, 50);
    let merchant = Address::generate(&env);
    let buyer = Address::generate(&env);
    let init = make_vault_init(&env, &merchant);
    env.cost_estimate().budget().reset_unlimited();
    client.deploy_for_participants(&init, &buyer);
}

// Measured 15,598,651 CPU instructions; ceiling = ceil(15,598,651 * 1.15) = 17,938,449.
#[test]
#[budget_cpu_lt(17938449)]
fn budget_deploy_for_participants_200_vaults() {
    let env = Env::default();
    let client = setup_factory(&env);
    seed_vaults(&env, &client, 200);
    let merchant = Address::generate(&env);
    let buyer = Address::generate(&env);
    let init = make_vault_init(&env, &merchant);
    env.cost_estimate().budget().reset_unlimited();
    client.deploy_for_participants(&init, &buyer);
}

// Measured 2,511,397 CPU instructions; ceiling = ceil(2,511,397 * 1.15) = 2,888,107.
#[test]
#[budget_cpu_lt(2888107)]
fn budget_get_vaults_50() {
    let env = Env::default();
    let client = setup_factory(&env);
    seed_vaults(&env, &client, 50);
    env.cost_estimate().budget().reset_unlimited();
    client.get_vaults();
}

// Measured 12,487,314 CPU instructions; ceiling = ceil(12,487,314 * 1.15) = 14,360,412.
#[test]
#[budget_cpu_lt(14360412)]
fn budget_get_vaults_200() {
    let env = Env::default();
    let client = setup_factory(&env);
    seed_vaults(&env, &client, 200);
    env.cost_estimate().budget().reset_unlimited();
    client.get_vaults();
}
