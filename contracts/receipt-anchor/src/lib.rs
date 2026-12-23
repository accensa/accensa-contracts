#![no_std]

pub mod events;
pub mod incremental_merkle;
pub mod merkle;
pub mod signatures;
pub mod zk_verifier;

use accensa_common::Error;
use soroban_sdk::{
    contract, contractclient, contractevent, contractimpl, contractmeta, contracttype, Address,
    BytesN, ContractExecutable, Env, InvokeError, String, Vec,
};
pub use zk_verifier::{VerifyingKey, ZkProof};

contractmeta!(key = "name", val = "ReceiptAnchor");
contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
contractmeta!(
    key = "repo",
    val = "https://github.com/accensa/accensa-contracts"
);
contractmeta!(key = "commit", val = env!("GIT_SHA"));
contractmeta!(key = "commit_dirty", val = env!("GIT_DIRTY"));
contractmeta!(
    key = "rsrvmeta",
    val = r#"{"repository":"https://github.com/accensa/accensa-contracts","description":"State-minimized receipt anchoring contract for x402 on Stellar"}"#
);

#[contracttype]
/// Router storage keys: admin/config and the live-shard set in instance storage, the `(shard_id, shard_index)` deploy map, and the per-merchant token bucket in persistent storage.
pub enum DataKey {
    Admin,
    /// Per-logical-shard batch count. Each `shard_id` owns an independent
    /// batch stream that starts at `1`, so one region/asset type can anchor
    /// concurrently with another without sharing numbering or the
    /// duplicate-root check.
    ShardBatchCount(u64),
    /// Per-logical-shard prune cursor (`PrunedUpTo`), mirroring the
    /// contiguous-prefix guarantee independently for each `shard_id`.
    ShardPrunedUpTo(u64),
    /// Per-logical-shard historical root ring buffer.
    ShardRootBuffer(u64),
    /// The set of logical `shard_id`s that have anchored at least one batch,
    /// in first-use (insertion) order. Lets callers enumerate the live shards
    /// via `get_shard_ids`.
    ShardIds,
    /// Admin-configured token-bucket rate limit for `anchor_batch`.
    /// `{0, 0}` (the default) disables rate limiting.
    RateLimitConfig,
    /// Per-identity token-bucket state, keyed by the anchoring identity
    /// (the merchant). Written only while rate limiting is enabled.
    RateLimitBucket(Address),
    /// The installed `ReceiptShard` wasm hash, set at `initialize` and used by
    /// the router to deploy every subsequent storage shard.
    ShardWasmHash,
    /// Maps a storage-shard index (`(batch_id-1) % SHARD_CAPACITY`, computed
    /// within a logical `shard_id`'s own stream) to the deployed storage
    /// shard's contract address. Keyed by `(logical shard_id, storage index)`
    /// so logical shards isolate their storage shards from one another.
    Shard(u64, u64),
    /// Proposed admin address pending acceptance via `accept_admin` (issue #288).
    PendingAdmin,
    /// Append-only incremental Merkle tree state (issue #424): leaf count,
    /// current root and packed frontier. See [`incremental_merkle`].
    IncrementalTree,
    /// Admin-configured token asset in which every `ReceiptShard` this router
    /// deploys pays pruning bounties (issue #998). Absent means the router
    /// refuses to deploy a shard until an admin calls `set_bounty_asset`.
    BountyAsset,
}

/// Admin-configurable token-bucket rate limit applied to `anchor_batch`.
///
/// `burst_capacity` is the maximum number of anchors an identity may submit
/// back-to-back before the bucket empties; the bucket then refills at one
/// token per `refill_interval_secs` seconds, capped at `burst_capacity`. A
/// config of `{0, 0}` disables rate limiting entirely (the default). This
/// subsumes the previous fixed "minimum interval" limiter: that behaviour is
/// exactly `{burst_capacity: 1, refill_interval_secs: <interval>}`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RateLimitConfig {
    pub burst_capacity: u32,
    pub refill_interval_secs: u32,
}

/// Per-identity token-bucket state: tokens currently in the bucket and the
/// ledger timestamp of the last refill. Packed into a single 12-byte
/// persistent entry per identity, the only tracking storage the rate limiter
/// needs.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BucketState {
    pub tokens: u32,
    pub last_refill: u64,
}

/// Structurally identical to `receipt-shard::BatchRecord`. See that crate for
/// why the two are duplicated instead of shared: it keeps each contract's wasm
/// independently buildable without a wasm-export collision from depending on
/// the other's `#[contract]` crate directly.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatchRecord {
    /// SHA-256 Merkle root over the batch's receipt leaves, supplied to `anchor_batch` and read by `verify_receipt`.
    pub root: BytesN<32>,
    /// Number of receipt leaves in the batch, caller-supplied; `anchor_batch` rejects values above `MAX_BATCH_SIZE`.
    pub count: u32,
    /// Caller-supplied start of the batch's reporting period, stored verbatim; the contract never interprets it.
    pub period_start: u64,
    /// Caller-supplied end of the batch's reporting period, stored verbatim; the contract never interprets it.
    pub period_end: u64,
    /// Ledger sequence when the record was written, set by the storage shard from `env.ledger().sequence()`.
    pub anchored_ledger: u32,
}

/// The `ReceiptShard` entry points this router calls into. Declared as a
/// trait (rather than depending on the `receipt-shard` crate) so
/// `#[contractclient]` can generate `ShardClient` without pulling the shard's
/// own `#[contract]` exports into this contract's wasm.
#[contractclient(name = "ShardClient")]
pub trait ShardInterface {
    fn anchor_batch(
        env: Env,
        batch_id: u64,
        root: BytesN<32>,
        count: u32,
        period_start: u64,
        period_end: u64,
    ) -> Result<(), Error>;
    /// Conflict-aware variant used by [`ReceiptAnchor::anchor_batch_internal`]
    /// (issue #995). Unlike the legacy entry it reports a duplicate-root
    /// conflict instead of overwriting the stored record.
    fn anchor_batch_checked(
        env: Env,
        batch_id: u64,
        root: BytesN<32>,
        count: u32,
        period_start: u64,
        period_end: u64,
    ) -> Result<(), Error>;
    fn get_batch(env: Env, batch_id: u64) -> Result<BatchRecord, Error>;
    fn verify_receipt(
        env: Env,
        batch_id: u64,
        leaf: BytesN<32>,
        proof: Vec<BytesN<32>>,
    ) -> Result<bool, Error>;
    fn extend_batch_ttl(env: Env, batch_id: u64) -> Result<(), Error>;
    fn prune_batches(
        env: Env,
        before_ledger: u32,
        max_batches: u32,
        high_water_batch_id: u64,
    ) -> (u64, u64);
}

/// Emitted when a merchant anchors a batch of receipts.
///
/// Topics: `("anchor_event", shard_id, batch_id)`. The data map mirrors
/// [`BatchRecord`], so indexers can decode it with the same shape returned by
/// `get_batch`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnchorEvent {
    #[topic]
    /// Shard identifier for the anchored receipt stream.
    pub shard_id: u64,
    #[topic]
    /// Identifier of the anchored batch within the shard.
    pub batch_id: u64,
    /// Root hash committed for this batch.
    pub root: BytesN<32>,
    /// Number of receipts included in the batch.
    pub count: u32,
    /// Start of the batch's covered receipt period.
    pub period_start: u64,
    /// End of the batch's covered receipt period.
    pub period_end: u64,
    /// Ledger sequence at which this batch was anchored.
    pub anchored_ledger: u32,
}

/// Emitted when a merchant prunes a contiguous prefix of a shard's batch
/// stream.
///
/// Topics: `("prune_event", shard_id, start_batch_id)`. Pruning is per logical
/// shard, so `shard_id` is required to disambiguate the range. The deleted
/// batch ids are exactly `[start_batch_id, end_batch_id]` — inclusive on both
/// ends — and every id in between, so a reader can drop all batches in the
/// closed range from its index. Not emitted when a call prunes nothing (the
/// cursor did not advance).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PruneEvent {
    #[topic]
    pub shard_id: u64,
    #[topic]
    pub start_batch_id: u64,
    pub end_batch_id: u64,
}

/// Emitted when the router spawns a new storage shard to hold a fresh capacity
/// range within a logical `shard_id`'s batch stream.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShardCreatedEvent {
    #[topic]
    /// Logical `shard_id` whose independent batch stream this storage shard
    /// serves, as supplied by the merchant to `anchor_batch`.
    pub shard_id: u64,
    #[topic]
    /// Zero-based index of this storage shard within `shard_id`'s stream,
    /// computed by `anchor_batch` as `(batch_id - 1) / SHARD_CAPACITY`.
    pub shard_index: u64,
    /// Address of the deployed `ReceiptShard`, derived from the deterministic
    /// `(shard_id, shard_index)` salt and stored under
    /// `DataKey::Shard(shard_id, shard_index)`; `get_shard_address` reads it.
    pub shard_address: Address,
    /// First batch id this shard accepts (inclusive), computed when the shard
    /// is deployed as `shard_index * SHARD_CAPACITY + 1`.
    pub start_batch_id: u64,
    /// One past the last batch id this shard accepts, so the shard covers the
    /// half-open range `[start_batch_id, end_batch_id)` and is deployed with
    /// `end_batch_id = start_batch_id + SHARD_CAPACITY`.
    pub end_batch_id: u64,
}

/// Emitted once by [`ReceiptAnchor::initialize`], after the admin, shard wasm
/// hash and default configuration have been written. Lets indexers discover a
/// new anchor deployment (and its merchant) from the event log alone.
///
/// Topics: `("initialized_event", merchant)`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InitializedEvent {
    #[topic]
    pub merchant: Address,
    pub shard_wasm_hash: BytesN<32>,
    pub ledger: u32,
}

/// Emitted when the merchant reconfigures the `anchor_batch` token-bucket rate
/// limit via [`ReceiptAnchor::set_anchor_rate_limit`].
///
/// Topics: `("rate_limit_updated_event", previous_burst_capacity,
/// previous_refill_interval_secs)`. The topics carry the configuration in
/// force *before* the change and the data map the one in force *after* it, so
/// a reader reconstructing the limiter never needs to join two events. A
/// `{0, 0}` pair means rate limiting is disabled.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RateLimitUpdatedEvent {
    #[topic]
    /// Burst capacity in force *before* the change, in whole anchors: the
    /// max number of `anchor_batch` submissions an identity could make
    /// back-to-back. `0` only as part of the disabled `{0, 0}` config.
    /// Written here by [`ReceiptAnchor::set_anchor_rate_limit`] from the
    /// stored [`RateLimitConfig`].
    pub previous_burst_capacity: u32,
    #[topic]
    /// Seconds per one-token refill of the bucket in force *before* the
    /// change. `0` only as part of the disabled `{0, 0}` config. Written by
    /// [`ReceiptAnchor::set_anchor_rate_limit`] from the stored
    /// [`RateLimitConfig`].
    pub previous_refill_interval_secs: u32,
    /// Burst capacity configured *after* the change, in whole anchors: the
    /// number of back-to-back `anchor_batch` submissions the limiter now
    /// allows (capped at 1000, `MAX_RATE_BURST`). Written by
    /// [`ReceiptAnchor::set_anchor_rate_limit`] from its caller's argument
    /// and read by `anchor_batch`'s admission check.
    pub new_burst_capacity: u32,
    /// Seconds per one-token refill configured *after* the change (capped at
    /// 86,400, `MAX_RATE_REFILL_INTERVAL`). Written by
    /// [`ReceiptAnchor::set_anchor_rate_limit`] from its caller's argument
    /// and read by `anchor_batch`'s admission check.
    pub new_refill_interval_secs: u32,
    /// Sequence number of the ledger that executed
    /// [`ReceiptAnchor::set_anchor_rate_limit`]
    /// (`env.ledger().sequence()` at publish time), not a wall-clock
    /// timestamp. Set only by that function, the event's sole publisher.
    pub ledger: u32,
}

/// Emitted when the merchant reconfigures the minimum interval (in seconds)
/// between consecutive anchors via [`ReceiptAnchor::set_min_anchor_interval`].
///
/// Topics: `("anchor_interval_updated_event", previous_interval)` — the
/// configuration in force *before* the change; the data map carries the new
/// one. `0` disables the check.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnchorIntervalUpdatedEvent {
    #[topic]
    pub previous_interval: u32,
    pub new_interval: u32,
    pub ledger: u32,
}

/// Emitted when the merchant reconfigures the token asset shards use to pay
/// pruning bounties via [`ReceiptAnchor::set_bounty_asset`] (issue #998).
///
/// Topics: `("bounty_asset_updated_event", previous_asset)` — the asset in
/// force *before* the change (`None` on the first configuration); the data map
/// carries the new asset and the ledger that executed the change.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyAssetUpdatedEvent {
    #[topic]
    pub previous_asset: Option<Address>,
    pub new_asset: Address,
    pub ledger: u32,
}

/// Emitted when a receipt leaf is appended to the incremental Merkle tree.
///
/// Topics: `("receipt_leaf_inserted_event", leaf_index)`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReceiptLeafInsertedEvent {
    #[topic]
    pub leaf_index: u64,
    pub leaf: BytesN<32>,
    /// Tree root after the insertion.
    pub root: BytesN<32>,
}

/// Approximately 30 days of ledgers, assuming ~5 seconds per ledger.
/// 60 * 60 * 24 * 30 / 5 = 518,400.
/// This ensures batches survive for long-term audit use before requiring a TTL bump or restoration.
const TTL_EXTEND: u32 = 518_400;
/// The threshold before TTL is actually bumped, to prevent spamming updates on every call.
const TTL_THRESHOLD: u32 = 100;

const MAX_BATCH_SIZE: u32 = 1000;

/// Maximum valid Merkle proof length, derived from MAX_BATCH_SIZE.
/// A batch of N leaves produces a tree of depth ⌈log₂(N)⌉. For
/// MAX_BATCH_SIZE = 1000, that is 10. Any proof longer is malformed.
const MAX_PROOF_LEN: u32 = 10;

// Compile-time assertion: MAX_PROOF_LEN must equal ⌈log₂(MAX_BATCH_SIZE)⌉.
const _: () = assert!(
    MAX_PROOF_LEN >= 1
        && (1u32 << (MAX_PROOF_LEN - 1)) < MAX_BATCH_SIZE
        && (1u32 << MAX_PROOF_LEN) >= MAX_BATCH_SIZE,
    "MAX_PROOF_LEN must equal ⌈log₂(MAX_BATCH_SIZE)⌉; update together"
);

/// Maximum number of batches to delete in a single `prune_batches` call.
/// Keeps per-transaction compute bounded; callers resume by invoking again
/// (the `PrunedUpTo` cursor advances across calls, potentially across shards).
#[allow(dead_code)]
const MAX_PRUNE_BATCHES: u32 = 100;

/// Maximum number of historical roots retained in the ring buffer.
/// Proofs are valid against any root still in the buffer.
const ROOT_BUFFER_SIZE: u32 = 100;

/// Maximum allowed burst capacity for the anchor rate limiter. Caps how many
/// back-to-back anchors a single identity can submit before the bucket
/// refills, so an admin cannot configure the burst so large that the
/// protection is meaningless.
/// Upper bound on the configurable minimum anchor interval (24 h).
const MAX_ANCHOR_INTERVAL: u32 = 86_400;

const MAX_RATE_BURST: u32 = 1000;

/// Maximum allowed refill interval for the anchor rate limiter (24 hours in
/// seconds). Prevents the admin from setting an interval so long that
/// legitimate anchoring becomes impossible.
const MAX_RATE_REFILL_INTERVAL: u32 = 86_400;

/// How many batch ids each shard holds before the factory spawns the next
/// one. A shard's persistent storage holds at most `SHARD_CAPACITY`
/// `BatchRecord` entries, keeping its footprint bounded regardless of how
/// much total history `ReceiptAnchor` has anchored.
const SHARD_CAPACITY: u64 = 200;

#[contract]
/// The `ReceiptAnchor` router: holds admin, configuration and the `(shard_id, shard_index) -> Address` map, and forwards every batch read and write to the deployed `ReceiptShard`.
pub struct ReceiptAnchor;

#[contractimpl]
impl ReceiptAnchor {
    /// Binds this deployment to `merchant` as admin and pins the `ReceiptShard` wasm hash the router deploys shards with; needs no auth and runs once — returns `Error::AlreadyInitialized` when an admin is already set.
    pub fn initialize(
        env: Env,
        merchant: Address,
        shard_wasm_hash: BytesN<32>,
    ) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &merchant);
        env.storage()
            .instance()
            .set(&DataKey::ShardIds, &Vec::<u64>::new(&env));
        env.storage().instance().set(
            &DataKey::RateLimitConfig,
            &RateLimitConfig {
                burst_capacity: 0,
                refill_interval_secs: 0,
            },
        );
        env.storage()
            .instance()
            .set(&DataKey::ShardWasmHash, &shard_wasm_hash);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);

        InitializedEvent {
            merchant,
            shard_wasm_hash,
            ledger: env.ledger().sequence(),
        }
        .publish(&env);

        Ok(())
    }

    /// Anchors a batch of receipts for `shard_id` using a state root.
    ///
    /// `shard_id` is a logical partition of the merchant's receipts (region,
    /// asset type, etc.). Each `shard_id` owns an independent batch stream, so
    /// different shards can be anchored concurrently and share no batch
    /// numbering, no duplicate-root check, and no root history.
    pub fn anchor_batch(
        env: Env,
        shard_id: u64,
        root: BytesN<32>,
        count: u32,
        period_start: u64,
        period_end: u64,
    ) -> Result<u64, Error> {
        Self::anchor_batch_internal(&env, shard_id, root, count, period_start, period_end)
    }

    /// Anchors a batch of receipts for `shard_id` by verifying a ZK validity
    /// proof of the state root. Returns the assigned `batch_id` (in that
    /// shard's own stream) upon successful verification.
    pub fn anchor_batch_zk(
        env: Env,
        shard_id: u64,
        state_root: BytesN<32>,
        proof: ZkProof,
        count: u32,
        period_start: u64,
        period_end: u64,
    ) -> Result<u64, Error> {
        let is_valid = zk_verifier::verify_batch_zk_proof(&env, &state_root, &proof, count)?;
        if !is_valid {
            return Err(Error::InvalidProof);
        }
        Self::anchor_batch_internal(&env, shard_id, state_root, count, period_start, period_end)
    }

    /// Internal batch anchoring helper.
    fn anchor_batch_internal(
        env: &Env,
        shard_id: u64,
        root: BytesN<32>,
        count: u32,
        period_start: u64,
        period_end: u64,
    ) -> Result<u64, Error> {
        if count > MAX_BATCH_SIZE {
            return Err(Error::BatchTooLarge);
        }

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        // Token-bucket rate limit, enforced only when the admin has configured
        // one. Phase 1 (here) is a read-only admission check: it refills the
        // bucket with tokens earned over the elapsed refill intervals and
        // rejects the anchor when the bucket is empty, without writing any
        // state. The token itself is consumed in phase 2 after the anchor has
        // been written, so a failed anchor (e.g. a duplicate root) does not
        // spend a token. When rate limiting is disabled this costs exactly one
        // instance-storage read — nothing is written and no bucket entry is
        // ever created. The limiter is global per merchant (v1 scope), not per
        // shard.
        let rate_limit: RateLimitConfig = env
            .storage()
            .instance()
            .get(&DataKey::RateLimitConfig)
            .unwrap_or(RateLimitConfig {
                burst_capacity: 0,
                refill_interval_secs: 0,
            });
        let rate_limit_active =
            rate_limit.burst_capacity > 0 && rate_limit.refill_interval_secs > 0;
        let bucket_key = if rate_limit_active {
            let key = DataKey::RateLimitBucket(merchant.clone());
            Self::rate_limit_admitted(env, &key, &rate_limit)?;
            Some(key)
        } else {
            None
        };

        // The duplicate-root check is scoped to this shard's own stream: the
        // latest batch of *this* shard, not a global last batch.
        let batch_count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ShardBatchCount(shard_id))
            .unwrap_or(0);
        Self::check_no_duplicate_root(env, shard_id, batch_count, &root)?;
        let batch_id = batch_count + 1;
        let shard_index = (batch_id - 1) / SHARD_CAPACITY;
        let shard_addr = Self::get_or_create_shard(env, shard_id, shard_index)?;

        let anchored_ledger = env.ledger().sequence();
        Self::unwrap_shard_result(ShardClient::new(env, &shard_addr).try_anchor_batch_checked(
            &batch_id,
            &root,
            &count,
            &period_start,
            &period_end,
        ))?;

        env.storage()
            .instance()
            .set(&DataKey::ShardBatchCount(shard_id), &batch_id);
        Self::register_shard_id(env, shard_id);

        // Phase 2 of the rate limit: spend the token now that the anchor
        // succeeded, persisting the bucket alongside the batch.
        if let Some(key) = bucket_key {
            Self::rate_limit_consume(env, &key, &rate_limit);
        }

        // Push root into this shard's ring buffer, evicting the oldest if full.
        Self::push_shard_root(env, shard_id, &root);

        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);

        events::publish(
            env,
            events::ReceiptAction::Anchor,
            batch_id,
            events::AnchorPayload {
                schema_version: events::SCHEMA_VERSION,
                timestamp: env.ledger().timestamp(),
                root,
                shard_id,
                count,
                period_start,
                period_end,
                anchored_ledger,
            },
        );

        Ok(batch_id)
    }

    /// Guard against anchoring the same root twice in a row for this shard.
    fn check_no_duplicate_root(
        env: &Env,
        shard_id: u64,
        batch_count: u64,
        root: &BytesN<32>,
    ) -> Result<(), Error> {
        if batch_count > 0 {
            if let Ok(last_batch) = Self::get_batch(env.clone(), shard_id, batch_count) {
                if last_batch.root == *root {
                    return Err(Error::DuplicateRoot);
                }
            }
        }
        Ok(())
    }

    /// Append `root` to this shard's ring buffer, evicting the oldest when full.
    ///
    /// The buffer is one persistent entry per `shard_id`, not part of the
    /// router's instance entry: a full 100-root history is ~3.2 KB, so keeping
    /// it in instance storage would grow the single ledger entry that every
    /// call to this contract loads and archives, and would grow it again for
    /// every logical shard. The write extends that entry's TTL with the same
    /// constants the rate-limit bucket uses, so an actively-anchoring shard
    /// never has its root history archived mid-stream.
    fn push_shard_root(env: &Env, shard_id: u64, root: &BytesN<32>) {
        let key = DataKey::ShardRootBuffer(shard_id);
        let mut buffer: Vec<BytesN<32>> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(env));
        if buffer.len() >= ROOT_BUFFER_SIZE {
            buffer.remove(0);
        }
        buffer.push_back(root.clone());
        env.storage().persistent().set(&key, &buffer);
        env.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
    }

    /// Verifies a Groth16 zero-knowledge proof against public inputs and a verifying key.
    pub fn verify_zk_proof(
        env: Env,
        proof: ZkProof,
        vk: VerifyingKey,
        public_inputs: Vec<BytesN<32>>,
    ) -> Result<bool, Error> {
        zk_verifier::verify_groth16(&env, &proof, &vk, &public_inputs)
    }

    /// Reads `batch_id` from `shard_id`'s stream via the storage shard that owns it; read-only. Returns `Error::BatchNotFound` when `batch_id` is `0` or that storage shard was never deployed, `Error::ShardCallFailed` when the shard call returns an unexpected shape, and otherwise propagates the shard's own error.
    pub fn get_batch(env: Env, shard_id: u64, batch_id: u64) -> Result<BatchRecord, Error> {
        let shard_addr = Self::shard_for_batch(&env, shard_id, batch_id)?;
        Self::unwrap_shard_result(ShardClient::new(&env, &shard_addr).try_get_batch(&batch_id))
    }

    /// Verifies `leaf` against the root anchored at `batch_id` in `shard_id`'s stream, delegating the Merkle check to that batch's storage shard; read-only. Returns `Ok(true)`/`Ok(false)` for a well-formed proof, `Error::ProofTooLong` when `proof` exceeds [`MAX_PROOF_LEN`] (checked before the batch lookup), `Error::BatchNotFound` when `batch_id` is `0` or its storage shard was never deployed, and `Error::ShardCallFailed` for an unexpected shard answer.
    pub fn verify_receipt(
        env: Env,
        shard_id: u64,
        batch_id: u64,
        leaf: BytesN<32>,
        proof: Vec<BytesN<32>>,
    ) -> Result<bool, Error> {
        if proof.len() > MAX_PROOF_LEN {
            return Err(Error::ProofTooLong);
        }
        let shard_addr = Self::shard_for_batch(&env, shard_id, batch_id)?;
        Self::unwrap_shard_result(
            ShardClient::new(&env, &shard_addr).try_verify_receipt(&batch_id, &leaf, &proof),
        )
    }

    /// Verify that `leaf` (the SHA-256 hash of an off-chain receipt) belongs
    /// to the batch committed as `root` in `shard_id`.
    ///
    /// `proof` is the sorted-pair sibling path from leaf to root (ADR-001),
    /// at most [`MAX_PROOF_LEN`] hashes. Sorted-pair hashing carries no
    /// left/right position, so no leaf index is needed or accepted.
    ///
    /// Returns `Ok(true)` for a valid proof and `Ok(false)` for an invalid
    /// one. Fails with [`Error::RootNotFound`] if `root` is not among the
    /// shard's retained roots, and [`Error::ProofTooLong`] for oversize
    /// proofs.
    pub fn verify_receipt_leaf(
        env: Env,
        shard_id: u64,
        root: BytesN<32>,
        leaf: BytesN<32>,
        proof: Vec<BytesN<32>>,
    ) -> Result<bool, Error> {
        Self::verify_receipt_by_root(env, shard_id, root, leaf, proof)
    }

    /// Verify a receipt against any root in `shard_id`'s historical ring
    /// buffer. Returns `true` if the root is in the buffer AND the Merkle
    /// proof is valid. Roots are isolated per shard, so a root anchored in one
    /// shard is not verifiable by root in another.
    pub fn verify_receipt_by_root(
        env: Env,
        shard_id: u64,
        root: BytesN<32>,
        leaf: BytesN<32>,
        proof: Vec<BytesN<32>>,
    ) -> Result<bool, Error> {
        if proof.len() > MAX_PROOF_LEN {
            return Err(Error::ProofTooLong);
        }
        Self::require_initialized(&env)?;
        // A shard with no anchored roots has an empty root history, so any
        // root is unknown.
        let buffer: Vec<BytesN<32>> = env
            .storage()
            .persistent()
            .get(&DataKey::ShardRootBuffer(shard_id))
            .unwrap_or_else(|| Vec::new(&env));

        let mut found = false;
        for stored_root in buffer.iter() {
            if stored_root == root {
                found = true;
                break;
            }
        }
        if !found {
            return Err(Error::RootNotFound);
        }

        Ok(merkle::verify(&root, &leaf, &proof))
    }

    /// Returns the current ring buffer of historical roots for `shard_id`
    /// (read-only).
    pub fn get_root_buffer(env: Env, shard_id: u64) -> Vec<BytesN<32>> {
        env.storage()
            .persistent()
            .get(&DataKey::ShardRootBuffer(shard_id))
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Returns the maximum number of historical roots retained in the ring buffer.
    pub fn get_root_buffer_size(_env: Env) -> u32 {
        ROOT_BUFFER_SIZE
    }

    /// Returns the latest root anchored for `shard_id`, if any.
    pub fn get_shard_root(env: Env, shard_id: u64) -> Result<BytesN<32>, Error> {
        Self::require_initialized(&env)?;
        let count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ShardBatchCount(shard_id))
            .unwrap_or(0);
        if count == 0 {
            return Err(Error::BatchNotFound);
        }
        let last = Self::get_batch(env, shard_id, count)?;
        Ok(last.root)
    }

    /// Returns the logical `shard_id`s that have anchored at least one batch,
    /// in first-use order.
    pub fn get_shard_ids(env: Env) -> Vec<u64> {
        env.storage()
            .instance()
            .get(&DataKey::ShardIds)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// The package version this contract was built from, the same value
    /// `contractmeta!` records. No auth: read-only, and callable before
    /// initialization, so a deployment can be checked against its source.
    pub fn get_version(env: Env) -> String {
        String::from_str(&env, env!("CARGO_PKG_VERSION"))
    }

    /// Returns the number of batches anchored for `shard_id`. Returns `0` for
    /// an as-yet-unused shard once the contract is initialized; `NotInitialized`
    /// before the contract itself has been initialized.
    pub fn get_batch_count(env: Env, shard_id: u64) -> Result<u64, Error> {
        Self::require_initialized(&env)?;
        Ok(env
            .storage()
            .instance()
            .get(&DataKey::ShardBatchCount(shard_id))
            .unwrap_or(0))
    }

    /// Configures the token-bucket rate limit applied to `anchor_batch`.
    ///
    /// `burst_capacity` anchors may be submitted back-to-back before the
    /// bucket empties; it then refills one token every
    /// `refill_interval_secs` seconds, capped at `burst_capacity`. Setting
    /// both to `0` disables rate-limiting entirely (the default).
    ///
    /// Caps: `burst_capacity <= MAX_RATE_BURST` (1000) and
    /// `refill_interval_secs <= MAX_RATE_REFILL_INTERVAL` (86,400 / 24 h). A
    /// config with exactly one zeroed parameter (or either above its cap) is
    /// rejected with `InvalidRateLimitConfig`.
    pub fn set_anchor_rate_limit(
        env: Env,
        burst_capacity: u32,
        refill_interval_secs: u32,
    ) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let config = RateLimitConfig {
            burst_capacity,
            refill_interval_secs,
        };
        if !Self::is_valid_rate_limit(&config) {
            return Err(Error::InvalidRateLimitConfig);
        }

        Self::write_rate_limit(&env, &config);
        Ok(())
    }

    fn write_rate_limit(env: &Env, config: &RateLimitConfig) {
        // Capture the configuration in force before the overwrite so the event
        // can carry both sides of the change.
        let previous: RateLimitConfig = env
            .storage()
            .instance()
            .get(&DataKey::RateLimitConfig)
            .unwrap_or(RateLimitConfig {
                burst_capacity: 0,
                refill_interval_secs: 0,
            });

        env.storage()
            .instance()
            .set(&DataKey::RateLimitConfig, config);

        RateLimitUpdatedEvent {
            previous_burst_capacity: previous.burst_capacity,
            previous_refill_interval_secs: previous.refill_interval_secs,
            new_burst_capacity: config.burst_capacity,
            new_refill_interval_secs: config.refill_interval_secs,
            ledger: env.ledger().sequence(),
        }
        .publish(env);
    }

    /// Sets the minimum interval (in seconds) between consecutive anchors.
    ///
    /// The accepted range is `0..=MAX_ANCHOR_INTERVAL` (86,400 / 24 h), ceiling
    /// inclusive; `0` disables rate-limiting entirely. An interval above the
    /// ceiling is rejected with [`Error::InvalidAmount`], the code for a
    /// rejected scalar argument. `Error::BatchTooLarge` belongs to
    /// `anchor_batch`'s receipt-count limit and is never returned here. A
    /// rejected call writes nothing and publishes no
    /// [`AnchorIntervalUpdatedEvent`].
    pub fn set_min_anchor_interval(env: Env, interval: u32) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        if interval > MAX_ANCHOR_INTERVAL {
            return Err(Error::InvalidAmount);
        }

        // Compatibility API: configure the same bucket that anchor_batch reads.
        let previous = Self::get_min_anchor_interval(env.clone());
        let config = RateLimitConfig {
            burst_capacity: u32::from(interval != 0),
            refill_interval_secs: interval,
        };
        Self::write_rate_limit(&env, &config);

        AnchorIntervalUpdatedEvent {
            previous_interval: previous,
            new_interval: interval,
            ledger: env.ledger().sequence(),
        }
        .publish(&env);

        Ok(())
    }

    /// Only a single-token bucket guarantees a minimum gap between anchors.
    pub fn get_min_anchor_interval(env: Env) -> u32 {
        let config = Self::get_anchor_rate_limit(env);
        if config.burst_capacity == 1 {
            config.refill_interval_secs
        } else {
            0
        }
    }

    /// Sets the token asset in which every shard this router deploys pays
    /// pruning bounties (issue #998). Admin auth required.
    ///
    /// Calling it again overwrites the previous asset and emits
    /// [`BountyAssetUpdatedEvent`]; shards already deployed keep the asset
    /// they were constructed with, so a change only applies to shards this
    /// router creates afterwards.
    pub fn set_bounty_asset(env: Env, asset: Address) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let previous: Option<Address> = env.storage().instance().get(&DataKey::BountyAsset);

        env.storage().instance().set(&DataKey::BountyAsset, &asset);

        BountyAssetUpdatedEvent {
            previous_asset: previous,
            new_asset: asset,
            ledger: env.ledger().sequence(),
        }
        .publish(&env);

        Ok(())
    }

    /// Returns the configured pruning-bounty asset (read-only), or
    /// `NotInitialized` when no admin has set one yet.
    pub fn get_bounty_asset(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::BountyAsset)
            .ok_or(Error::NotInitialized)
    }

    /// Append `leaf_hash` to the continuous-anchoring incremental Merkle tree
    /// (issue #424) and return its zero-based leaf index. Admin only.
    ///
    /// Costs at most [`incremental_merkle::MAX_DEPTH`] hashes and a single
    /// instance-storage write; the resulting root equals the batch root of
    /// every leaf inserted so far, so batch-style proofs verify against it.
    ///
    /// # Errors
    /// - `NotInitialized`: the contract has no admin.
    /// - `BatchTooLarge`: the tree already holds
    ///   [`incremental_merkle::MAX_LEAVES`] leaves.
    pub fn insert_receipt_leaf(env: Env, leaf_hash: BytesN<32>) -> Result<u64, Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let mut tree = env
            .storage()
            .instance()
            .get(&DataKey::IncrementalTree)
            .unwrap_or_else(|| incremental_merkle::empty(&env));
        let leaf_index = incremental_merkle::insert(&mut tree, &env, &leaf_hash)?;
        env.storage()
            .instance()
            .set(&DataKey::IncrementalTree, &tree);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);

        ReceiptLeafInsertedEvent {
            leaf_index,
            leaf: leaf_hash,
            root: tree.root,
        }
        .publish(&env);

        Ok(leaf_index)
    }

    /// Current root of the incremental Merkle tree (read-only).
    ///
    /// # Errors
    /// - `RootNotFound`: no leaf has been inserted yet.
    pub fn get_incremental_root(env: Env) -> Result<BytesN<32>, Error> {
        env.storage()
            .instance()
            .get::<_, incremental_merkle::IncrementalTree>(&DataKey::IncrementalTree)
            .map(|tree| tree.root)
            .ok_or(Error::RootNotFound)
    }

    /// Number of leaves in the incremental Merkle tree (read-only).
    pub fn get_incremental_leaf_count(env: Env) -> u64 {
        env.storage()
            .instance()
            .get::<_, incremental_merkle::IncrementalTree>(&DataKey::IncrementalTree)
            .map_or(0, |tree| tree.count)
    }

    /// Returns `SHARD_CAPACITY` (200): the number of `BatchRecord`s each storage shard holds before the router deploys the next one; read-only and infallible.
    pub fn get_shard_capacity(_env: Env) -> u64 {
        SHARD_CAPACITY
    }

    /// Returns the number of storage shards currently holding `shard_id`'s
    /// batch stream. Returns `0` for an as-yet-unused shard once the contract
    /// is initialized.
    pub fn get_shard_count(env: Env, shard_id: u64) -> Result<u64, Error> {
        Self::require_initialized(&env)?;
        let batch_count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ShardBatchCount(shard_id))
            .unwrap_or(0);
        if batch_count == 0 {
            Ok(0)
        } else {
            Ok((batch_count - 1) / SHARD_CAPACITY + 1)
        }
    }

    /// Returns the storage-shard address holding `shard_id`'s
    /// `shard_index`-th capacity chunk.
    pub fn get_shard_address(env: Env, shard_id: u64, shard_index: u64) -> Result<Address, Error> {
        let key = DataKey::Shard(shard_id, shard_index);
        env.storage()
            .instance()
            .get(&key)
            .ok_or(Error::BatchNotFound)
    }

    /// Returns the current anchor rate-limit configuration (read-only).
    /// Returns `{0, 0}` (rate limiting disabled) if unset or the contract is
    /// not yet initialized.
    pub fn get_anchor_rate_limit(env: Env) -> RateLimitConfig {
        env.storage()
            .instance()
            .get(&DataKey::RateLimitConfig)
            .unwrap_or(RateLimitConfig {
                burst_capacity: 0,
                refill_interval_secs: 0,
            })
    }

    /// Whether a config is acceptable: `{0, 0}` disables, otherwise both
    /// parameters must be positive and within their caps.
    fn is_valid_rate_limit(config: &RateLimitConfig) -> bool {
        if config.burst_capacity == 0 && config.refill_interval_secs == 0 {
            return true;
        }
        config.burst_capacity > 0
            && config.refill_interval_secs > 0
            && config.burst_capacity <= MAX_RATE_BURST
            && config.refill_interval_secs <= MAX_RATE_REFILL_INTERVAL
    }

    /// Phase 1 of the token bucket: refill the identity's bucket with the
    /// tokens it has earned over the elapsed refill intervals (capped at the
    /// burst capacity) and reject the anchor if the bucket is empty. Read-only
    /// — no state is written here, so a later failure does not spend a token.
    /// A missing bucket (first anchor) is treated as full, allowing the first
    /// `burst_capacity` anchors through back-to-back.
    fn rate_limit_admitted(
        env: &Env,
        key: &DataKey,
        config: &RateLimitConfig,
    ) -> Result<(), Error> {
        let now = env.ledger().timestamp();
        let mut state = env
            .storage()
            .persistent()
            .get::<_, BucketState>(key)
            .unwrap_or(BucketState {
                tokens: config.burst_capacity,
                last_refill: now,
            });

        Self::refill_bucket(&mut state, now, config);

        if state.tokens == 0 {
            return Err(Error::AnchorRateLimited);
        }
        Ok(())
    }

    /// Phase 2 of the token bucket: spend one token and persist the bucket
    /// after the anchor has been written successfully. The entry's TTL is
    /// extended alongside so an actively-anchoring identity never has its
    /// bucket archived mid-burst.
    fn rate_limit_consume(env: &Env, key: &DataKey, config: &RateLimitConfig) {
        let now = env.ledger().timestamp();
        let mut state = env
            .storage()
            .persistent()
            .get::<_, BucketState>(key)
            .unwrap_or(BucketState {
                tokens: config.burst_capacity,
                last_refill: now,
            });

        Self::refill_bucket(&mut state, now, config);
        state.tokens = state.tokens.saturating_sub(1);
        // A token carried over from a larger burst may predate this anchor.
        if config.burst_capacity == 1 {
            state.last_refill = now;
        }
        env.storage().persistent().set(key, &state);
        env.storage()
            .persistent()
            .extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND);
    }

    /// Adds the tokens earned over the elapsed refill intervals since
    /// `last_refill` (one token per `refill_interval_secs`, integer division),
    /// capped at `burst_capacity`. Resets `last_refill` to `now` only when at
    /// least one token was actually earned, so sub-interval time is never
    /// discarded while the bucket is still empty.
    fn refill_bucket(state: &mut BucketState, now: u64, config: &RateLimitConfig) {
        // A smaller burst takes effect even before the next refill.
        state.tokens = state.tokens.min(config.burst_capacity);
        let elapsed = now.saturating_sub(state.last_refill);
        if elapsed >= config.refill_interval_secs as u64 {
            let refilled = elapsed / config.refill_interval_secs as u64;
            // Saturating: an outlandish `elapsed` (dormant contract, hostile
            // test ledger) must clamp to the burst, never overflow.
            state.tokens = (state.tokens as u64)
                .saturating_add(refilled)
                .min(config.burst_capacity as u64) as u32;
            state.last_refill = now;
        }
    }
    /// Returns the admin (merchant) address, or `NotInitialized` if the
    /// contract has not been initialized.
    pub fn get_admin(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)
    }

    /// Proposes a two-step transfer of the admin role to `proposed` (issue #288).
    /// The transfer is not effective until `proposed` calls `accept_admin`.
    pub fn transfer_admin(env: Env, proposed: Address) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &proposed);
        Ok(())
    }

    /// Completes the pending admin transfer. Must be called by the address
    /// that was passed to `transfer_admin`; clears the pending entry on success.
    pub fn accept_admin(env: Env) -> Result<(), Error> {
        let proposed: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .ok_or(Error::NoPendingTransfer)?;
        proposed.require_auth();
        env.storage().instance().set(&DataKey::Admin, &proposed);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        Ok(())
    }

    /// Returns the proposed admin address, or `NoPendingTransfer` if none.
    pub fn get_pending_admin(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .ok_or(Error::NoPendingTransfer)
    }

    /// Returns `NotInitialized` unless the contract has been initialized
    /// (i.e. an admin is set). Per-shard state is lazily created, so a shard's
    /// absent keys must not be mistaken for an uninitialized contract.
    fn require_initialized(env: &Env) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            Ok(())
        } else {
            Err(Error::NotInitialized)
        }
    }

    /// Returns the pruned-up-to batch ID for `shard_id`. Batches in that
    /// shard's stream with IDs less than or equal to this value have been
    /// pruned and are no longer verifiable on-chain. Returns `1` (nothing
    /// pruned) for an as-yet-unused shard once the contract is initialized.
    pub fn get_pruned_up_to(env: Env, shard_id: u64) -> Result<u64, Error> {
        Self::require_initialized(&env)?;
        Ok(env
            .storage()
            .instance()
            .get(&DataKey::ShardPrunedUpTo(shard_id))
            .unwrap_or(1))
    }

    /// Returns the maximum batch size supported by an anchor.
    pub fn get_max_batch_size(_env: Env) -> u32 {
        MAX_BATCH_SIZE
    }

    /// Extends the persistent TTL of a batch record in `shard_id`'s stream.
    pub fn extend_batch_ttl(env: Env, shard_id: u64, batch_id: u64) -> Result<(), Error> {
        let shard_addr = Self::shard_for_batch(&env, shard_id, batch_id)?;
        Self::unwrap_shard_result(
            ShardClient::new(&env, &shard_addr).try_extend_batch_ttl(&batch_id),
        )
    }

    /// Returns the maximum proof length supported by the verifier.
    pub fn get_max_proof_len(_env: Env) -> u32 {
        MAX_PROOF_LEN
    }

    /// Prunes `shard_id`'s batches anchored prior to `before_ledger`. Each
    /// logical shard prunes independently against its own cursor.
    pub fn prune_batches(env: Env, shard_id: u64, before_ledger: u32) -> Result<u64, Error> {
        let mut pruned_count: u64 = 0;
        let mut cursor: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ShardPrunedUpTo(shard_id))
            .unwrap_or(1);
        let batch_count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ShardBatchCount(shard_id))
            .unwrap_or(0);
        // Where the cursor started, i.e. the first batch id this call could
        // have deleted. If the cursor advances, every batch id in
        // `[start_batch_id, cursor)` was deleted (or was already absent).
        let start_batch_id = cursor;

        while cursor <= batch_count && (pruned_count as u32) < MAX_PRUNE_BATCHES {
            let shard_addr = match Self::shard_for_batch(&env, shard_id, cursor) {
                Ok(addr) => addr,
                Err(_) => {
                    cursor += 1;
                    pruned_count += 1;
                    continue;
                }
            };

            let shard_client = ShardClient::new(&env, &shard_addr);
            let max_to_prune = MAX_PRUNE_BATCHES.saturating_sub(pruned_count as u32);
            let (next_cursor, count) =
                shard_client.prune_batches(&before_ledger, &max_to_prune, &(batch_count + 1));
            pruned_count += count;
            if next_cursor == cursor {
                break;
            }
            cursor = next_cursor;
        }

        env.storage()
            .instance()
            .set(&DataKey::ShardPrunedUpTo(shard_id), &cursor);

        // Emit only when the cursor actually advanced: every no-op call
        // re-persists the untouched cursor, and spamming the log on those
        // would drown the real pruning signal. On an advance the deleted
        // batch ids are exactly `[start_batch_id, cursor)`, so the event
        // brackets the range inclusive on both ends.
        if cursor > start_batch_id {
            events::publish(
                &env,
                events::ReceiptAction::Prune,
                start_batch_id,
                events::PrunePayload {
                    schema_version: events::SCHEMA_VERSION,
                    timestamp: env.ledger().timestamp(),
                    shard_id,
                    start_batch_id,
                    end_batch_id: cursor - 1,
                },
            );
        }

        Ok(cursor)
    }

    /// Returns the storage-shard address that owns `batch_id` in `shard_id`'s
    /// stream, deploying it if this is the first batch to land in its capacity
    /// range.
    fn get_or_create_shard(env: &Env, shard_id: u64, shard_index: u64) -> Result<Address, Error> {
        let key = DataKey::Shard(shard_id, shard_index);
        if let Some(addr) = env.storage().instance().get::<_, Address>(&key) {
            return Ok(addr);
        }

        let wasm_hash: BytesN<32> = env
            .storage()
            .instance()
            .get(&DataKey::ShardWasmHash)
            .ok_or(Error::NotInitialized)?;

        // Every shard pays pruning bounties only in this asset (issue #998).
        // Refuse to deploy one the router cannot arm with an asset, rather
        // than creating a shard whose bounty claims would all fail closed.
        let bounty_asset: Address = env
            .storage()
            .instance()
            .get(&DataKey::BountyAsset)
            .ok_or(Error::NotInitialized)?;

        let start_batch_id = shard_index * SHARD_CAPACITY + 1;
        let end_batch_id = start_batch_id + SHARD_CAPACITY;

        // The salt composes both the logical `shard_id` (high 8 bytes) and the
        // storage index (low 8 bytes), so (shard_id, index) always resolves to
        // the same address and distinct pairs never collide.
        let salt = Self::shard_salt(env, shard_id, shard_index);
        let shard_addr = env.deployer().with_current_contract(salt).deploy_contract(
            ContractExecutable::Wasm(wasm_hash),
            (
                env.current_contract_address(),
                start_batch_id,
                end_batch_id,
                bounty_asset,
            ),
        );

        env.storage().instance().set(&key, &shard_addr);

        ShardCreatedEvent {
            shard_id,
            shard_index,
            shard_address: shard_addr.clone(),
            start_batch_id,
            end_batch_id,
        }
        .publish(env);

        Ok(shard_addr)
    }

    /// Deterministic per-(shard_id, storage-index) deploy salt: the logical
    /// `shard_id` in the high 8 bytes and the storage `shard_index` in the low
    /// 8 bytes, zero-padded. Deterministic so the same pair always resolves to
    /// the same address, and distinct across pairs so storage shards never
    /// collide — even across logical shards (e.g. shard 1 index 0 vs shard 0
    /// index 1).
    fn shard_salt(env: &Env, shard_id: u64, shard_index: u64) -> BytesN<32> {
        let mut bytes = [0u8; 32];
        bytes[16..24].copy_from_slice(&shard_id.to_be_bytes());
        bytes[24..32].copy_from_slice(&shard_index.to_be_bytes());
        BytesN::from_array(env, &bytes)
    }

    fn shard_for_batch(env: &Env, shard_id: u64, batch_id: u64) -> Result<Address, Error> {
        if batch_id == 0 {
            return Err(Error::BatchNotFound);
        }
        let shard_index = (batch_id - 1) / SHARD_CAPACITY;
        env.storage()
            .instance()
            .get(&DataKey::Shard(shard_id, shard_index))
            .ok_or(Error::BatchNotFound)
    }

    /// Records `shard_id` in the `ShardIds` enumeration set if it is not
    /// already there, preserving first-use order.
    fn register_shard_id(env: &Env, shard_id: u64) {
        let mut ids: Vec<u64> = env
            .storage()
            .instance()
            .get(&DataKey::ShardIds)
            .unwrap_or_else(|| Vec::new(env));
        if !ids.iter().any(|id| id == shard_id) {
            ids.push_back(shard_id);
            env.storage().instance().set(&DataKey::ShardIds, &ids);
        }
    }

    fn unwrap_shard_result<T, C>(
        res: Result<Result<T, C>, Result<Error, InvokeError>>,
    ) -> Result<T, Error> {
        match res {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(_)) => Err(Error::ShardCallFailed),
            Err(Ok(e)) => Err(e),
            Err(Err(_)) => Err(Error::ShardCallFailed),
        }
    }
}

#[cfg(test)]
mod event_specs;
#[cfg(test)]
mod fuzz_test;
#[cfg(test)]
mod incremental_api_test;
#[cfg(test)]
mod signatures_test;
#[cfg(test)]
mod test;

// Tier A soroban-budget-assert gates. Compiled only when the `budget-assert`
// feature is enabled (the budget CI job), so the normal test/clippy runs stay
// free of the prebuilt-WASM requirement and the `budget_macros` dev-dependency.
#[cfg(all(test, feature = "budget-assert"))]
mod budget_test;
