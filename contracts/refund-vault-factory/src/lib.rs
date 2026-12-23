//! Deploys lightweight [`accensa_common::VaultInit`]-configured vault
//! instances for many merchants off a single factory (issue #129).
//!
//! The factory owns the deployment inputs a merchant should not be able to
//! pick at will — the vault `wasm_hash` and the addresses of the stateless
//! policy contracts — and binds each `deploy_vault` to the merchant via
//! [`soroban_sdk::Address::require_auth`]. Addresses are deterministic: a salt
//! is derived from the merchant and a monotonically increasing counter, so a
//! given merchant always lands on an address within a fixed salt family.
//!
//! Policy-resolution rule: a nonzero field in the merchant-supplied
//! [`accensa_common::VaultInit`] wins; `None` falls back to the factory's
//! global policy addresses (set at initialization, rotatable by the admin).
//! A vault with a `None` policy on a nonzero gate is deployed but refuses
//! that gate at claim time with
//! [`accensa_common::Error::PolicyContractsNotConfigured`]; the factory
//! operator's job is to never let that happen.

#![no_std]

pub mod fee;
use accensa_common::VaultInit;
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, symbol_short, xdr::ToXdr,
    Address, BytesN, ContractExecutable, Env, Symbol, Vec,
};

pub mod tvl;

pub(crate) const KEY_ADMIN: Symbol = symbol_short!("admin");
pub(crate) const KEY_VAULT_WASM: Symbol = symbol_short!("vwasm");
pub(crate) const KEY_TIME: Symbol = symbol_short!("time");
pub(crate) const KEY_VDF: Symbol = symbol_short!("vdf");
pub(crate) const KEY_NEXT_SALT: Symbol = symbol_short!("nsalt");
pub(crate) const KEY_INITED: Symbol = symbol_short!("inited");

mod deploy;

/// Emitted with the merchant as a topic when `deploy_vault` mints a new vault
/// instance.
#[contractevent]
pub struct VaultDeployedEvent {
    #[topic]
    pub merchant: Address,
    pub vault: Address,
}

/// Error variants returned by the refund vault factory.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// `initialize` / `__constructor` was called more than once.
    AlreadyInitialized = 1,
    /// The factory was never initialized.
    NotInitialized = 2,
    /// The caller is not the factory admin.
    NotAuthorized = 3,
    /// `set_vault_wasm` cannot clear the hash (only replace it).
    InvalidWasmHash = 4,
    /// The merchant attempted to deploy with a pre-emptive salt collision.
    SaltCollision = 5,
    FeeExceedsHardcap = 6,
    /// A checked fee calculation would overflow.
    MathOverflow = 7,
}

/// Storage keys for the index-based vault registry (issue #1063).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// Number of vaults deployed by the factory so far.
    VaultCount,
    /// Address of the vault at the given zero-based index.
    Vault(u32),
}

/// Factory contract that deploys policy-bounded refund vault instances for merchants.
#[contract]
pub struct RefundVaultFactory;

#[contractimpl]
impl RefundVaultFactory {
    /// Constructor (factory-wired deployments): records the admin, the vault
    /// `wasm_hash` the factory may deploy, and the default policy addresses.
    pub fn __constructor(
        env: Env,
        admin: Address,
        vault_wasm_hash: BytesN<32>,
        time_policy: Option<Address>,
        vdf_policy: Option<Address>,
    ) -> Result<(), Error> {
        init(&env, admin, vault_wasm_hash, time_policy, vdf_policy)
    }

    /// `initialize` alias of [`__constructor`](Self::__constructor) for
    /// environments where deploy-via-constructor is unavailable.
    pub fn initialize(
        env: Env,
        admin: Address,
        vault_wasm_hash: BytesN<32>,
        time_policy: Option<Address>,
        vdf_policy: Option<Address>,
    ) -> Result<(), Error> {
        init(&env, admin, vault_wasm_hash, time_policy, vdf_policy)
    }

    /// Deploys a vault instance configured by `init` on the factory's
    /// counter-derived salt family. Requires the merchant's authorization
    /// (griefing cannot be engineered on someone else's salt family). Returns
    /// the new vault's address deterministically.
    pub fn deploy_vault(env: Env, init: VaultInit) -> Result<Address, Error> {
        Self::create_vault(env, init, None)
    }

    /// Deploys a vault instance configured by `init`, optionally on a
    /// merchant-supplied 32-byte salt. Requires the merchant's authorization.
    ///
    /// With `None` the factory falls back to its counter-derived salt family
    /// (the `deploy_vault` behavior). With `Some(salt)` the deployment
    /// address is derived deterministically as
    /// [`DeployerWithCurrentContract::deployed_address`] of `salt`, so an
    /// identical salt always reproduces an identical vault address; reusing an
    /// already-deployed salt reverts with [`Error::SaltCollision`].
    pub fn create_vault(
        env: Env,
        init: VaultInit,
        salt: Option<BytesN<32>>,
    ) -> Result<Address, Error> {
        require_initialized(&env)?;
        init.merchant.require_auth();
        crate::fee::validate_fee_cap(&env, init.fee_bps)?;

        let time_policy = init
            .time_policy
            .clone()
            .or_else(|| env.storage().persistent().get(&KEY_TIME));
        let vdf_policy = init
            .vdf_policy
            .clone()
            .or_else(|| env.storage().persistent().get(&KEY_VDF));

        let salt = match salt {
            Some(salt) => {
                let derived = env
                    .deployer()
                    .with_current_contract(salt.clone())
                    .deployed_address();
                if is_tracked_vault(&env, &derived) {
                    return Err(Error::SaltCollision);
                }
                salt
            }
            None => next_salt(&env, &init.merchant),
        };
        let wasm_hash: BytesN<32> = env
            .storage()
            .persistent()
            .get(&KEY_VAULT_WASM)
            .ok_or(Error::NotInitialized)?;

        let vault_init = VaultInit {
            merchant: init.merchant.clone(),
            token: init.token.clone(),
            time_policy,
            vdf_policy,
            fee_bps: init.fee_bps,
            fee_recipient: init.fee_recipient.clone(),
            refund_window: init.refund_window,
            deadline: init.deadline,
            vdf_delay: init.vdf_delay,
        };

        let vault = env
            .deployer()
            .with_current_contract(salt)
            .deploy_contract(ContractExecutable::Wasm(wasm_hash), (vault_init,));

        let count = vault_count(&env);
        env.storage()
            .persistent()
            .set(&DataKey::Vault(count), &vault);
        env.storage()
            .persistent()
            .set(&DataKey::VaultCount, &(count + 1));

        VaultDeployedEvent {
            merchant: init.merchant.clone(),
            vault: vault.clone(),
        }
        .publish(&env);

        Ok(vault)
    }

    /// Rotates the default time-policy address shares to future vaults.
    pub fn set_time_policy_contract(env: Env, address: Option<Address>) -> Result<(), Error> {
        require_admin(&env)?;
        match address {
            Some(policy) => env.storage().persistent().set(&KEY_TIME, &policy),
            None => env.storage().persistent().remove(&KEY_TIME),
        }
        Ok(())
    }

    /// Rotates the default VDF-policy address shares to future vaults.
    pub fn set_vdf_policy_contract(env: Env, address: Option<Address>) -> Result<(), Error> {
        require_admin(&env)?;
        match address {
            Some(policy) => env.storage().persistent().set(&KEY_VDF, &policy),
            None => env.storage().persistent().remove(&KEY_VDF),
        }
        Ok(())
    }

    /// Swaps the vault `wasm_hash` used for future deployments (admin only).
    pub fn set_vault_wasm(env: Env, vault_wasm_hash: BytesN<32>) -> Result<(), Error> {
        require_admin(&env)?;
        if vault_wasm_hash.to_array().iter().all(|b| *b == 0u8) {
            return Err(Error::InvalidWasmHash);
        }
        env.storage()
            .persistent()
            .set(&KEY_VAULT_WASM, &vault_wasm_hash);
        Ok(())
    }

    /// Returns the factory admin address, or `None` if uninitialized.
    pub fn get_admin(env: Env) -> Option<Address> {
        env.storage().persistent().get(&KEY_ADMIN)
    }

    /// Returns the WASM hash used for deploying new vault instances, or `None` if not set.
    pub fn get_vault_wasm(env: Env) -> Option<BytesN<32>> {
        env.storage().persistent().get(&KEY_VAULT_WASM)
    }

    /// Returns the default time-policy contract address, or `None` if not configured.
    pub fn get_time_policy_contract(env: Env) -> Option<Address> {
        env.storage().persistent().get(&KEY_TIME)
    }

    /// Returns the default VDF-policy contract address, or `None` if not configured.
    pub fn get_vdf_policy_contract(env: Env) -> Option<Address> {
        env.storage().persistent().get(&KEY_VDF)
    }

    pub fn get_vaults(env: Env) -> Vec<Address> {
        let count = vault_count(&env);
        Self::get_vaults_paginated(env, 0, count)
    }

    /// Returns up to `limit` tracked vaults starting at zero-based index `start`.
    /// Reads only the requested index-keyed entries; returns an empty vector
    /// when `start` is at or beyond the vault count.
    pub fn get_vaults_paginated(env: Env, start: u32, limit: u32) -> Vec<Address> {
        let mut vaults = Vec::new(&env);
        let count = vault_count(&env);
        if limit == 0 || start >= count {
            return vaults;
        }
        let end = start.saturating_add(limit).min(count);
        for index in start..end {
            if let Some(vault) = env
                .storage()
                .persistent()
                .get::<_, Address>(&DataKey::Vault(index))
            {
                vaults.push_back(vault);
            }
        }
        vaults
    }

    /// Returns the monotonic counter used to derive deterministic deployment salts.
    pub fn get_next_salt(env: Env) -> u128 {
        env.storage()
            .persistent()
            .get::<_, u128>(&KEY_NEXT_SALT)
            .unwrap_or(0)
    }

    /// Read-only: the deterministic address a vault deployed with `salt` will
    /// land on (`create_vault` with `Some(salt)`), before actually deploying.
    ///
    /// Because deployment addresses are a pure function of the factory's own
    /// address and the salt, an identical salt always reproduces an identical
    /// derived address — merchants can use this to mint vanity/expected vault
    /// addresses off-chain.
    pub fn compute_vault_address(env: Env, salt: BytesN<32>) -> Address {
        env.deployer()
            .with_current_contract(salt)
            .deployed_address()
    }

    /// Deploys a vault for an escrow between `init.merchant` and `buyer`
    /// (CREATE2-style, issue #472). The salt is derived from the two
    /// participants, so the deployment address is a pure function of
    /// `(factory, buyer, merchant)` and can be predicted with
    /// [`Self::predict_address`] before deploying.
    pub fn deploy_for_participants(
        env: Env,
        init: VaultInit,
        buyer: Address,
    ) -> Result<Address, Error> {
        let salt = deploy::participant_salt(&env, &buyer, &init.merchant);
        Self::create_vault(env, init, Some(salt))
    }

    /// Read-only: the deterministic vault address for an escrow between
    /// `buyer` and `merchant` (issue #472), before the factory deploys it.
    ///
    /// Identical to `compute_vault_address(participant_salt(buyer, merchant))`
    /// and to the address `deploy_for_participants` will land on — so the two
    /// parties can agree on an escrow address off-chain and pre-fund it, and
    /// the factory will mint the vault there.
    pub fn predict_address(env: Env, buyer: Address, merchant: Address) -> Address {
        deploy::predict_address(&env, &buyer, &merchant)
    }
}

fn init(
    env: &Env,
    admin: Address,
    vault_wasm_hash: BytesN<32>,
    time_policy: Option<Address>,
    vdf_policy: Option<Address>,
) -> Result<(), Error> {
    if env.storage().persistent().has(&KEY_INITED) {
        return Err(Error::AlreadyInitialized);
    }
    admin.require_auth();
    env.storage().persistent().set(&KEY_ADMIN, &admin);
    env.storage()
        .persistent()
        .set(&KEY_VAULT_WASM, &vault_wasm_hash);
    if let Some(policy) = &time_policy {
        env.storage().persistent().set(&KEY_TIME, policy);
    }
    if let Some(policy) = &vdf_policy {
        env.storage().persistent().set(&KEY_VDF, policy);
    }
    env.storage().persistent().set(&KEY_NEXT_SALT, &0u128);
    env.storage().persistent().set(&KEY_INITED, &true);
    Ok(())
}

fn require_initialized(env: &Env) -> Result<(), Error> {
    if env.storage().persistent().has(&KEY_INITED) {
        Ok(())
    } else {
        Err(Error::NotInitialized)
    }
}

fn require_admin(env: &Env) -> Result<(), Error> {
    let admin: Address = env
        .storage()
        .persistent()
        .get(&KEY_ADMIN)
        .ok_or(Error::NotInitialized)?;
    admin.require_auth();
    Ok(())
}

fn next_salt(env: &Env, merchant: &Address) -> BytesN<32> {
    let counter: u128 = env.storage().persistent().get(&KEY_NEXT_SALT).unwrap_or(0);
    let mut buf = merchant.clone().to_xdr(env);
    buf.append(&counter.to_xdr(env));
    let salt: BytesN<32> = env.crypto().sha256(&buf).into();
    env.storage()
        .persistent()
        .set(&KEY_NEXT_SALT, &(counter + 1));
    salt
}

/// Whether a vault was already deployed at `address` by this factory. Used to
/// reject merchant-supplied salts whose derived address aliases an existing
/// vault (the `SaltCollision` guard).
fn is_tracked_vault(env: &Env, address: &Address) -> bool {
    let count = vault_count(env);
    (0..count).any(|index| {
        env.storage()
            .persistent()
            .get::<_, Address>(&DataKey::Vault(index))
            .as_ref()
            == Some(address)
    })
}

/// Number of vaults recorded in index-keyed storage.
pub(crate) fn vault_count(env: &Env) -> u32 {
    env.storage()
        .persistent()
        .get(&DataKey::VaultCount)
        .unwrap_or(0)
}

// Tier A soroban-budget-assert gates. Compiled only when the `budget-assert`
// feature is enabled (the budget CI job), so the normal test/clippy runs stay
// free of the prebuilt-WASM requirement and the `budget_macros` dev-dependency.
#[cfg(all(test, feature = "budget-assert"))]
mod budget_test;

#[cfg(test)]
mod admin_guard_test {
    use super::{Error, RefundVaultFactory};
    use soroban_sdk::{contract, contractimpl, BytesN, Env};

    #[contract]
    struct AdminGuardHarness;

    #[contractimpl]
    impl AdminGuardHarness {
        pub fn set_vault_wasm(env: Env, hash: BytesN<32>) -> Result<(), Error> {
            RefundVaultFactory::set_vault_wasm(env, hash)
        }
    }

    #[test]
    fn admin_only_returns_not_initialized_on_a_fresh_instance() {
        let env = Env::default();
        env.mock_all_auths();
        let contract = env.register(AdminGuardHarness, ());
        let client = AdminGuardHarnessClient::new(&env, &contract);
        let hash = BytesN::from_array(&env, &[7u8; 32]);

        assert_eq!(
            client.try_set_vault_wasm(&hash),
            Err(Ok(Error::NotInitialized))
        );
    }
}
