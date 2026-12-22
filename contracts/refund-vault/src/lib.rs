#![no_std]

use accensa_common::{
    math::{add_amounts, div_amounts, mul_amounts, mul_ratio, sub_amounts},
    storage::extend_instance_ttl,
    Error, PolicyContext, RefundPolicyClient, TimePolicyParams, VaultInit, VdfPolicyParams,
};
use soroban_sdk::{
    contract, contractevent, contractimpl, contractmeta, contracttype, token, xdr::ToXdr, Address,
    Bytes, BytesN, ContractExecutable, Env, String, Symbol, Vec,
};

contractmeta!(key = "name", val = "RefundVault");
contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
contractmeta!(
    key = "repo",
    val = "https://github.com/accensa/accensa-contracts"
);
contractmeta!(key = "commit", val = env!("GIT_SHA"));

contractmeta!(key = "commit_dirty", val = env!("GIT_DIRTY"));
contractmeta!(
    key = "rsrvmeta",
    val = r#"{"repository":"https://github.com/accensa/accensa-contracts","description":"Policy-bounded merchant refund vault for x402 on Stellar"}"#
);

/// Parameters for a single refund item processed in a batch via [`RefundVault::process_batch`].
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundParam {
    /// Unique reference identifying the payment; refunds are recorded under
    /// this key. Mirrors the `payment_ref` argument of [`RefundVault::refund`].
    pub payment_ref: BytesN<32>,
    /// Address that receives the refund.
    pub recipient: Address,
    /// Amount to refund in this call (before any configured fee is deducted).
    pub amount: i128,
    /// Ledger at which the original payment occurred (window is measured from
    /// here, never from a partial). Supplied fresh on every call.
    pub paid_at_ledger: u32,
    /// The original payment amount — the hard ceiling on cumulative refunds —
    /// supplied fresh on every call.
    pub payment_amount: i128,
    /// Wesolowski VDF proof, required when the policy carries a VDF delay
    /// (issue #138). The 256 bytes are the 128-byte big-endian output
    /// `x^(2^T) mod N` concatenated with the 128-byte witness `x^(floor(2^T/l))
    /// mod N`. `None` for policies without a delay.
    pub vdf_proof: Option<BytesN<256>>,
}

// soroban-sdk 29 removed `contracttype(export = false)`: the contract spec now
// includes only types reachable from the contract boundary. These keys are
// internal (no entry point takes or returns one), so they stay out of the spec
// without an attribute. The live layout is documented in
// `docs/storage-audit.md`.
/// Storage keys for the vault's instance, temporary, and persistent state.
#[contracttype]
pub enum DataKey {
    Admin,
    /// Per-instance domain separator (issue #136): `sha256(contract_address)`,
    /// written at `initialize`, binding off-chain signatures to this deployment.
    DomainSeparator,
    /// Monotonic authorization nonce (issue #136), incremented by signed
    /// multi-op calls.
    Nonce,
    Token,
    RefundWindow,
    /// Wall-clock deadline (Unix timestamp) after which refund claims are
    /// rejected. `0` (the default) means no deadline. Configured with the
    /// policy (propose/execute) and read at claim time in `refund`.
    RefundDeadline,
    /// VDF delay (in squarings) required to finalize refund claims against
    /// this policy (issue #138). `0` (the default) means no VDF proof is
    /// required. Configured with the policy (propose/execute) and read at
    /// claim time in `claim_single`.
    VdfDelay,
    /// Stateless time-policy contract (window + deadline gate, issue #129).
    ///
    /// The vault delegates the time gate to this address via the shared
    /// `RefundPolicy` interface. `None` (or unconfigured) means the gate is
    /// *not* delegated; a vault with an active time gate but no contract wired
    /// fails closed with `PolicyContractsNotConfigured`.
    TimePolicyContract,
    /// Stateless VDF-policy contract (proof gate, issue #129). Same semantics
    /// as [`DataKey::TimePolicyContract`] for the VDF proof gate.
    VdfPolicyContract,
    /// Refund fee, in basis points (1 bp = 0.01%), deducted from the amount
    /// sent to a refund recipient and paid to the fee recipient. `0` (the
    /// default) means no fee. Set via `set_fee_bps` and read at claim time.
    FeeBps,
    /// Address that receives the fee deducted from each refund. When unset,
    /// the merchant (admin) receives the fee. Set via `set_fee_recipient`.
    FeeRecipient,
    /// Cumulative refund record for a payment (new partial-refund layout).
    ///
    /// Stored under `RefundV2` so the decoder never attempts to interpret a
    /// legacy `Refund` record written by the single-refund rule.
    RefundV2(BytesN<32>),
    /// Legacy single-refund record (0.1.0 layout). Retained read-only for
    /// migration detection: a present `Refund` key means the payment was
    /// already fully refunded under the old rule.
    Refund(BytesN<32>),
    IsPaused,
    PendingAdmin,
    SettlementContract,
    /// Yield strategy contract address. Stored in **Persistent** storage so
    /// it is not loaded on every non-yield invocation (issue #131).
    YieldStrategy,
    /// Cumulative principal deployed to the yield strategy. Persistent
    /// storage; see `YieldStrategy` rationale above.
    DeployedPrincipal,
    /// Cumulative yield harvested from the strategy and held in the vault
    /// for operator withdrawal. Persistent storage (issue #131).
    HarvestedYield,
    /// Minimum liquid reserve ratio in basis points. Persistent storage
    /// (issue #131).
    ReserveRatio,
    /// Maximum deployment ratio in basis points. Persistent storage
    /// (issue #131).
    MaxDeployRatio,
    PendingPolicy,
    /// Whitelisted oracle contracts, in insertion order. The aggregator
    /// queries every whitelisted oracle for the same feed and takes the
    /// median of the fresh values, so no single provider is trusted.
    Oracles,
    /// Dynamic oracle policy gating refunds, if one is configured.
    OraclePolicy,
    /// Reentrancy guard flag. Set for the duration of any entry point that
    /// makes an external call (token transfer or yield-strategy invocation)
    /// so a callback into another guarded entry point during that call is
    /// rejected rather than allowed to observe pre-update state.
    ReentrancyLock,
    /// Monotonic storage-layout version. Missing on legacy deployments (v1).
    StorageVersion,
    /// A pending commit-reveal commitment (issue #128). Keyed by the
    /// SHA-256 commitment hash the merchant supplied; the value records who
    /// committed, which operation it is bound to, and the ledger it was
    /// committed at. Stored in Persistent storage (TTL-managed) because a
    /// commitment must survive until its reveal, which is guaranteed to be at
    /// least `COMMIT_MIN_DELAY_LEDGERS` ledgers later.
    Commit(BytesN<32>),
    /// Replay-protection nonce for a caller (issue #122). A per-user,
    /// sequential counter keyed by the authorized caller's address: every
    /// `refund`, `claim_batch`, and `process_batch` invocation must supply the
    /// caller's current nonce (starting at 0) and consumes it by incrementing
    /// on success, so replaying a previously-signed claim reverts with
    /// `StaleState`. Stored in Persistent storage (TTL-managed) so the counter
    /// survives independent of the vault's instance-storage TTL.
    UserNonce(Address),
    /// Per-recipient last claim wall-clock timestamp (Unix seconds).
    UserLastClaim(Address),
    /// Minimum seconds between successive claims for the same recipient.
    /// `0` (default) disables the cooldown.
    ClaimCooldown,
    /// Global last claim wall-clock timestamp (Unix seconds). Used when a
    /// global cooldown is configured.
    LastClaim,
    /// Residual refund balance strictly below which a closed escrow's
    /// remainder counts as dust (issue #427). Defaults to
    /// [`dust::DEFAULT_DUST_THRESHOLD`].
    DustThreshold,
    /// Treasury receiving swept dust (issue #427). Falls back to the fee
    /// recipient when unset.
    DustTreasury,
    /// Escrow record for an NFT held by the vault (issue #474). Keyed by the
    /// exact `(nft_contract, token_id)` pair so the released asset is always
    /// the deposited one; the value is the escrow's parties
    /// ([`nft_escrow::NftEscrowRecord`]).
    NftEscrow(Address, u128),
    /// Whitelist flag for a yield strategy (issue #415). Only approved
    /// strategies can be registered or receive deployments. Persistent.
    ApprovedStrategy(Address),
    /// Destination of harvested yield — the protocol treasury or a merchant
    /// rebate pool (issue #415). Falls back to the merchant when unset.
    /// Persistent.
    YieldRecipient,
    /// On-chain discount coupon NFT record (issue #453). Keyed by the
    /// merchant-assigned coupon id (u64). Persistent: survives across ledger
    /// epochs because a coupon may be redeemed long after it is minted.
    Coupon(u64),
    /// The merchant's fee ladder: a strictly increasing `Vec<MerchantTier>`.
    /// Instance storage. Absent until the merchant installs one, in which case
    /// the flat [`DataKey::FeeBps`] rate applies unchanged.
    TierLadder,
    /// The merchant's cached position on the fee ladder. Instance storage;
    /// mirrors the active rung's fee and the next promotion threshold so the
    /// claim hot path reads one small value instead of decoding the whole
    /// ladder on every claim. See `tiers`.
    TierState,
}

/// Persistent record tracking cumulative refund history and metadata for a payment reference.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundRecord {
    /// Cumulative amount refunded so far for this payment.
    pub amount_refunded: i128,
    /// The original payment amount — the hard ceiling on cumulative refunds.
    pub payment_amount: i128,
    /// The ledger at which the original payment occurred (window is measured
    /// from here, never from a partial).
    pub paid_at_ledger: u32,
    pub recipient: Address,
    /// Ledger of the most recent refund call.
    pub ledger: u32,
}

/// A pending policy change waiting for the timelock to expire.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyProposal {
    pub window: u32,
    /// Wall-clock deadline (Unix timestamp) after which refund claims are
    /// rejected. `0` disables the deadline ("no expiry").
    pub deadline: u64,
    /// VDF delay in squarings that a refund claim against this policy must
    /// prove. `0` (the default) means no VDF proof is required.
    pub vdf_delay: u32,
    pub proposed_at_ledger: u32,
}

/// A pending commit-reveal commitment (issue #128). Recorded by
/// [`RefundVault::commit`] under the commitment hash and consumed by
/// [`RefundVault::reveal`].
///
/// `operation` binds the commitment to a specific class of sensitive action
/// (e.g. `refund` or `policy`) so a commitment made for one action cannot be
/// revealed as another. `committed_at_ledger` feeds the minimum-delay check:
/// the reveal is only accepted once `COMMIT_MIN_DELAY_LEDGERS` ledgers have
/// elapsed since the commit.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRecord {
    pub caller: Address,
    pub operation: Symbol,
    pub committed_at_ledger: u32,
}

/// Parameters for a single refund claim, mirroring the arguments of
/// [`RefundVault::refund`]. One element of a [`RefundVault::claim_batch`]
/// call.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundClaim {
    pub payment_ref: BytesN<32>,
    pub recipient: Address,
    /// Amount to refund in this call (before any configured fee is deducted).
    pub amount: i128,
    /// Ledger at which the original payment occurred (window is measured from
    /// here, never from a partial).
    pub paid_at_ledger: u32,
    /// The original payment amount — the hard ceiling on cumulative refunds —
    /// supplied fresh on every claim.
    pub payment_amount: i128,
    /// Wesolowski VDF proof, required when the policy carries a VDF delay
    /// (issue #138). The 256 bytes are the 128-byte big-endian output
    /// `x^(2^T) mod N` concatenated with the 128-byte witness `x^(floor(2^T/l))
    /// mod N`. `None` for policies without a delay.
    pub vdf_proof: Option<BytesN<256>>,
}

/// Snapshot of the vault's yield strategy configuration and deployment metrics.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YieldInfo {
    /// Principal currently deployed to the active yield strategy. Maintained
    /// by the strategy module's deploy and recall paths and read by the
    /// per-deployment bounds checks.
    pub deployed_principal: i128,
    /// Cumulative yield withdrawn from the strategy and left in the vault,
    /// accumulated by [`RefundVault::harvest_yield`].
    pub harvested_yield: i128,
    /// Address of the active yield strategy contract, set by
    /// [`RefundVault::set_yield_strategy`]; `None` while no strategy is
    /// configured.
    pub strategy: Option<Address>,
    /// Minimum fraction of total vault value that must stay liquid, in basis
    /// points (2000 = 20%). Set by [`RefundVault::set_reserve_ratio`] and
    /// enforced by the deploy path.
    pub reserve_ratio: u32,
    /// Maximum fraction of total vault value that may be deployed to yield,
    /// in basis points (8000 = 80%). Set by
    /// [`RefundVault::set_max_deploy_ratio`] and enforced by the deploy path.
    pub max_deploy_ratio: u32,
}

/// Emitted when a (possibly partial) refund is made from the vault float via
/// the single-refund `refund` entry point.
///
/// Topics: `("refund_event", payment_ref)`. The data map carries the amount
/// for **this call** (`amount`) and the running total after it
/// (`cumulative_refunded`), so an indexer knows the state of a payment without
/// summing history.
///
/// Refunds processed through [`RefundVault::process_batch`] do **not** emit
/// one of these per item: a batch emits a single [`BatchRefundEvent`] instead
/// (see its docs for why).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundEvent {
    #[topic]
    pub payment_ref: BytesN<32>,
    /// Amount refunded in this call (before the fee is deducted).
    pub amount: i128,
    /// The fee deducted from `amount` and paid to the fee recipient in this
    /// call. `0` when no fee is configured.
    pub fee: i128,
    /// Running cumulative total across all refunds for this payment.
    pub cumulative_refunded: i128,
    pub recipient: Address,
    pub ledger: u32,
    /// Monotonic nonce at the time of this operation (issue #136).
    pub nonce: u64,
}

/// Emitted once per [`RefundVault::process_batch`] call instead of one
/// [`RefundEvent`] per item. Keeping the batch to a single compact event is
/// what lets 50+ refunds fit inside a transaction's contract-event budget.
///
/// Topics: `("batch_refund_event",)`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatchRefundEvent {
    /// The payment refs, in submission order.
    pub payment_refs: Vec<BytesN<32>>,
    /// Per-item outcome, aligned 1:1 with `payment_refs` (`true` = refund
    /// executed; `false` = item failed validation and was skipped).
    pub results: Vec<bool>,
}

/// Emitted when the admin changes the refund fee configuration (the basis-point
/// rate or the fee recipient).
///
/// Topics: `("fee_config_updated_event", field)` where `field` is the symbol
/// `fee_bps` or `fee_recipient`. The data map carries the *full* effective
/// configuration after the change, so a reader reconstructing fee logic never
/// needs to inspect two events.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeeConfigUpdatedEvent {
    #[topic]
    pub field: Symbol,
    pub fee_bps: u32,
    pub fee_recipient: Address,
}

/// Emitted when funds are deposited into the vault float via [`RefundVault::deposit`].
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepositEvent {
    #[topic]
    pub from: Address,
    pub amount: i128,
    /// Monotonic nonce at the time of this operation (issue #136).
    pub nonce: u64,
}

/// Emitted when the merchant pauses the vault, halting deposits, refunds and withdrawals.
///
/// Topics: `("pause_event", ledger)`. The ledger sequence lets an indexer
/// reconstruct the pause window from the event log alone.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PauseEvent {
    #[topic]
    pub ledger: u32,
}

/// Emitted when the merchant unpauses the vault.
///
/// Topics: `("unpause_event", ledger)`. Together with `PauseEvent` this
/// brackets a pause window in the event log.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnpauseEvent {
    #[topic]
    pub ledger: u32,
}

/// Emitted when funds are withdrawn from the vault float via [`RefundVault::withdraw`].
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WithdrawEvent {
    #[topic]
    pub to: Address,
    pub amount: i128,
    /// Monotonic nonce at the time of this operation (issue #136).
    pub nonce: u64,
}

/// Emitted when the admin initiates a two-step admin transfer via [`RefundVault::transfer_admin`].
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminTransferInitiatedEvent {
    #[topic]
    pub from: Address,
    #[topic]
    pub to: Address,
}

/// Emitted when the pending admin accepts the role transfer via [`RefundVault::accept_admin`].
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminTransferAcceptedEvent {
    #[topic]
    pub from: Address,
    #[topic]
    pub to: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YieldDeployedEvent {
    #[topic]
    pub strategy: Address,
    pub amount: i128,
    /// Monotonic nonce at the time of this operation (issue #136).
    pub nonce: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
/// Event emitted when principal is withdrawn from a yield strategy.
pub struct YieldWithdrawnEvent {
    #[topic]
    pub strategy: Address,
    pub principal: i128,
    pub yield_amount: i128,
    /// Monotonic nonce at the time of this operation (issue #136).
    pub nonce: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
/// Event emitted when yield is harvested from a strategy.
pub struct YieldHarvestedEvent {
    pub amount: i128,
    /// Monotonic nonce at the time of this operation (issue #136).
    pub nonce: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
/// Event emitted when a new refund policy is proposed.
pub struct PolicyProposedEvent {
    #[topic]
    pub window: u32,
    pub deadline: u64,
    pub proposed_at_ledger: u32,
    pub execute_after_ledger: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
/// Event emitted when a proposed refund policy is executed.
pub struct PolicyExecutedEvent {
    #[topic]
    pub window: u32,
    pub deadline: u64,
}

/// Emitted when the merchant installs (or replaces) the dynamic oracle
/// policy that gates refunds.
///
/// Topics: `("oracle_policy_set_event", feed_id)`. The data map carries the
/// threshold, the comparison direction and the staleness bound, so an indexer
/// can reconstruct the exact condition in force.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OraclePolicySetEvent {
    #[topic]
    pub feed_id: BytesN<32>,
    pub threshold: i128,
    pub refund_when_below: bool,
    pub max_staleness_ledgers: u32,
}

/// Emitted when the merchant removes the dynamic oracle policy, restoring
/// purely time-window-based refunds.
///
/// Topics: `("oracle_policy_cleared_event", feed_id)` — the feed of the
/// policy that was in force, captured before it was removed.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OraclePolicyClearedEvent {
    #[topic]
    pub feed_id: BytesN<32>,
}

/// Emitted when the merchant commits to a hashed intended action
/// (commit-reveal, issue #128).
///
/// Topics: `("commit_event", operation, commitment_hash)`. The data map
/// carries the ledger the commitment becomes eligible for reveal at.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitEvent {
    #[topic]
    pub operation: Symbol,
    #[topic]
    pub commitment_hash: BytesN<32>,
    /// The first ledger at which this commitment may be revealed
    /// (`committed_at_ledger + COMMIT_MIN_DELAY_LEDGERS`).
    pub reveal_at_ledger: u32,
}

/// Emitted when a pending commitment is revealed (commit-reveal, issue #128).
///
/// Topics: `("commit_revealed_event", operation, commitment_hash)`. The data
/// map carries the ledger at which the reveal was accepted.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRevealedEvent {
    #[topic]
    pub operation: Symbol,
    #[topic]
    pub commitment_hash: BytesN<32>,
    pub ledger: u32,
}

/// Emitted when a discount coupon NFT is applied to a deposit (issue #453).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CouponAppliedEvent {
    #[topic]
    /// Id of the coupon NFT applied, as passed to [`RefundVault::deposit`].
    pub coupon_id: u64,
    #[topic]
    /// Depositor who applied the coupon; must own `coupon_id`.
    pub holder: Address,
    /// Deposit amount before the discount, as passed to
    /// [`RefundVault::deposit`].
    pub original_amount: i128,
    /// Amount actually transferred after the discount is subtracted;
    /// computed by `coupons::apply_coupon`.
    pub effective_amount: i128,
    /// Coupon discount in basis points (100 = 1%), copied from the coupon
    /// record.
    pub discount_bps: u32,
}

pub mod coupons;
pub mod dust;
pub mod flash_loan;
pub mod nft_escrow;
pub mod oracle;
pub mod permit;
pub mod settlement;

pub mod strategy;
pub use strategy::{YieldStrategy, YieldStrategyClient};

pub mod tiers;

/// Approximately 30 days of ledgers, assuming ~5 seconds per ledger.
/// 60 * 60 * 24 * 30 / 5 = 518,400.
/// This ensures refund records survive long-term audit use before requiring a TTL bump or restoration.
const TTL_EXTEND: u32 = 518_400;
/// The threshold before TTL is actually bumped, to prevent spamming updates on every call.
const TTL_THRESHOLD: u32 = 100;
/// Timelock delay for policy changes in ledgers (~24 hours at 5s/ledger).
const POLICY_TIMELOCK: u32 = 17_280;

/// Minimum number of ledgers that must elapse between a commit and its
/// matching reveal (issue #128). By the time the merchant's reveal lands,
/// a would-be front-runner who observed the commit in the mempool has had a
/// fixed window in which to react — but the plaintext is never visible until
/// the reveal itself, so the attacker cannot reproduce the intended action to
/// submit it first. 7 ledgers (~35s at 5s/ledger) is long enough to make the
/// reordering useless while keeping the UX snappy.
const COMMIT_MIN_DELAY_LEDGERS: u32 = 7;
/// Maximum number of items allowed in a single batch call.
const MAX_BATCH_SIZE: u32 = 100;

/// Reentrancy guard for entry points that make an external call (a token
/// transfer or a yield-strategy invocation).
///
/// Soroban does not have EVM-style fallback functions, but an external call
/// still hands control to arbitrary contract code before this contract's own
/// state update runs: a non-standard token can invoke recipient/sender hooks
/// during `transfer`, and a registered yield strategy is fully untrusted
/// (`docs/AUDIT.md` §5, known issue #7) and can call straight back into any
/// `RefundVault` entry point from inside `deposit`/`withdraw`/`harvest`. A
/// single shared instance-storage flag protects every such entry point:
/// whichever one is first sets the flag before doing its external call and
/// clears it only after its own state has been fully written, so a reentrant
/// call — into the same entry point or a different one — observes the flag
/// set and is rejected with [`Error::ReentrancyBlocked`] instead of racing
/// ahead of the pending state update.
/// Increment the monotonic nonce and return its *previous* value (issue #136).
fn increment_nonce(env: &Env) -> u64 {
    let current: u64 = env.storage().instance().get(&DataKey::Nonce).unwrap_or(0);
    env.storage()
        .instance()
        .set(&DataKey::Nonce, &(current + 1));
    current
}

/// The emergency-stop guard (issue #446), read from the flag `pause` and
/// `unpause` own. Every mutating entry point refuses while it is set, so the
/// read lives here once instead of as a copy per call site (issue #969): a
/// change to the stop semantics — or to the error it reports — now reaches all
/// of them at once, and `tests/paused_guard_parity.rs` pins that each still
/// fires before its own argument, auth and nonce checks.
fn ensure_not_paused(env: &Env) -> Result<(), Error> {
    if env
        .storage()
        .instance()
        .get(&DataKey::IsPaused)
        .unwrap_or(false)
    {
        return Err(Error::Paused);
    }
    Ok(())
}

/// The caller's current replay-protection nonce (issue #122), defaulting to
/// `0` for a caller that has never submitted a claim. Read as the "expected
/// next nonce" for the next `refund`/`claim_batch`/`process_batch` call.
fn current_user_nonce(env: &Env, caller: &Address) -> u64 {
    env.storage()
        .persistent()
        .get(&DataKey::UserNonce(caller.clone()))
        .unwrap_or(0)
}

/// Validate that `provided` equals the caller's expected next nonce and, on
/// success, consume it by advancing the stored counter (issue #122).
///
/// A mismatch — whether a replay of an already-consumed nonce, or a skipped
/// one — reverts with `Error::StaleState`, mirroring the state-channel's
/// nonce-replay semantics.
fn check_and_bump_user_nonce(env: &Env, caller: &Address, provided: u64) -> Result<(), Error> {
    let key = DataKey::UserNonce(caller.clone());
    let expected: u64 = env.storage().persistent().get(&key).unwrap_or(0);
    if provided != expected {
        return Err(Error::StaleState);
    }
    env.storage().persistent().set(&key, &(expected + 1));
    Ok(())
}

/// How many ledgers to extend a payment's `RefundV2` record's TTL by, so the
/// double-refund guard cannot go archived while `refund` calls against that
/// payment are still policy-valid.
///
/// The guard in `refund` is `storage().persistent().get/has(RefundV2(..))`,
/// backed by a persistent entry whose TTL was, before this fix, always bumped
/// by a flat [`TTL_EXTEND`] (~30 days) regardless of the merchant's configured
/// `refund_window_ledgers`. A window longer than 30 days — or `0`, which
/// `refund` treats as "no time bound" — could then legitimately still accept
/// a partial refund on a payment whose guard entry had already aged past its
/// TTL and gone archived, because nothing but `refund` itself (or the manual
/// `extend_refund_ttl`) ever touched that TTL. Sizing the extension to the
/// window itself closes that gap: the record is kept live for exactly as
/// long as the policy says another `refund` call could legitimately arrive.
///
/// `window == 0` mirrors `refund`'s own "no expiry" semantics: rather than
/// picking an arbitrary flat interval, extend to the network's actual
/// maximum TTL so the guard is never the reason a policy that says "any time"
/// stops holding.
///
/// Callers must pass the *returned value itself* as `extend_ttl`'s
/// `threshold` argument, not [`TTL_THRESHOLD`]. A freshly written entry
/// already carries the network's `min_persistent_entry_ttl` floor, which on
/// any realistic network exceeds `TTL_THRESHOLD` (100 ledgers, ~8 minutes) —
/// so `extend_ttl(TTL_THRESHOLD, extend_to)` is a no-op right after `set`,
/// no matter what `extend_to` is, and the record is left at the network
/// floor rather than the intended TTL. Using the target as its own
/// threshold (`extend_ttl(extend_to, extend_to)`) instead extends whenever
/// the current TTL is below what's needed, which is the actual invariant
/// this guard is supposed to hold.
fn refund_record_ttl_extend_to(env: &Env, window: u32, paid_at_ledger: u32) -> u32 {
    if window == 0 {
        return env.storage().max_ttl();
    }
    let target_live_until = paid_at_ledger.saturating_add(window);
    let current_ledger = env.ledger().sequence();
    target_live_until
        .saturating_sub(current_ledger)
        .max(TTL_EXTEND)
}

/// Helper to extend the TTL of a persistent yield-storage entry (issue #131).
///
/// Threshold == extend_to (not `TTL_THRESHOLD`): a freshly written entry
/// already carries the network's `min_persistent_entry_ttl` floor, which on
/// any realistic network exceeds `TTL_THRESHOLD` (100 ledgers) — so
/// `extend_ttl(TTL_THRESHOLD, TTL_EXTEND)` would be a no-op right after
/// `set`, leaving the entry at the floor instead of the intended TTL.
fn persist_yield_ttl(env: &Env, key: &DataKey) {
    env.storage()
        .persistent()
        .extend_ttl(key, TTL_EXTEND, TTL_EXTEND);
}

/// Whether a reserve floor and a deployment ceiling can both be honoured
/// (issue #965).
///
/// `reserve_ratio` is the share of total value that must stay liquid and
/// `max_deploy_ratio` the share that may leave. A pair summing past 10,000 bp
/// therefore promises more deployment than the reserve permits: with 8,000 and
/// 5,000 the deploy path's reserve floor caps output at 20 % and the 50 %
/// ceiling can never bind, so the merchant's stated limit is silently
/// unreachable. Rejecting the pair where it is configured turns that into a
/// configuration error.
///
/// Each side is `Option`al because a key that has never been set has no stored
/// value to conflict with — only the defaults `deploy_to_yield` applies when it
/// reads them (a zero reserve and a full 10,000 bp ceiling), and treating those
/// as configured would make the first `set_reserve_ratio` on a fresh vault
/// impossible. So only the second of the two calls can be rejected, which is
/// the same asymmetry the setters already have.
fn ratios_compatible(reserve: Option<u32>, max_deploy: Option<u32>) -> Result<(), Error> {
    if let (Some(reserve), Some(max_deploy)) = (reserve, max_deploy) {
        // Both operands are already range-checked to `<= 10_000` by the caller,
        // so the sum cannot overflow a `u32`.
        if reserve + max_deploy > 10_000 {
            return Err(Error::InvalidRatio);
        }
    }
    Ok(())
}

/// Refund fee in raw token units: `ceil(amount * fee_bps / 10_000)`.
///
/// Rounding **always rounds up**, so a remainder smaller than one smallest
/// unit of the token is collected by the protocol (the fee recipient) rather
/// than silently dropped.
///
/// The computation is overflow-free for every valid input (`amount > 0`,
/// `fee_bps <= 10_000`) without host 256-bit arithmetic: decomposing
/// `amount = q*10_000 + r` gives the equivalent `q*fee_bps + ceil(r*fee_bps/10_000)`,
/// where `q*fee_bps <= q*10_000 <= amount` fits in i128 and the remainder term
/// `r*fee_bps` never exceeds `9_999 * 10_000`.
fn refund_fee(amount: i128, fee_bps: u32) -> i128 {
    let q = amount / 10_000;
    let r = amount % 10_000;
    // `refund_fee` returns a plain `i128`, so the failure arm is the stated
    // precondition `fee_bps <= 10_000` — enforced by `set_fee_bps` and by the
    // constant `FLASH_LOAN_FEE_BPS` — plus the callers' `amount > 0`. Under it
    // both decomposition terms are provably in range: `q * fee_bps <=
    // q * 10_000 <= amount` and `|r * fee_bps| <= 9_999 * 10_000`. Every step
    // is checked rather than relying on the release profile's overflow trap
    // (issue #717); the `.expect` arms state the invariant instead of clamping.
    let whole = mul_amounts(q, fee_bps as i128)
        .expect("fee_bps <= 10_000, so q * fee_bps <= q * 10_000 <= amount");
    let fractional = add_amounts(
        mul_amounts(r, fee_bps as i128)
            .expect("r is within -9_999..=9_999 and fee_bps <= 10_000, so the product fits"),
        9_999,
    )
    .expect("r * fee_bps <= 99_990_000, so adding 9_999 cannot overflow");
    let rounded =
        div_amounts(fractional, 10_000).expect("the denominator is the non-zero constant 10_000");
    add_amounts(whole, rounded).expect("whole + rounded is at most |amount| plus one unit")
}

/// The address that receives refund fees: the explicitly-configured fee
/// recipient when one has been set, otherwise the merchant (admin). Fees thus
/// always have a deterministic destination and can never silently vanish into
/// an unconfigured "dead" address.
fn active_fee_recipient(env: &Env) -> Result<Address, Error> {
    if let Some(r) = env.storage().instance().get(&DataKey::FeeRecipient) {
        Ok(r)
    } else {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)
    }
}

/// Cached policy-level state that is constant for the duration of a
/// transaction. Read once per entry point (or per batch) to avoid redundant
/// storage reads inside [`claim_single`].
///
/// Distinct from [`accensa_common::PolicyContext`], which is the per-claim
/// argument the stateless policy contracts decode.
struct PolicyCache {
    refund_window: u32,
    refund_deadline: u64,
    time_policy_contract: Option<Address>,
    oracle_policy: Option<oracle::OraclePolicy>,
    vdf_delay: u32,
    vdf_policy_contract: Option<Address>,
    token_addr: Address,
    fee_bps: u32,
    /// Whether a merchant fee ladder is installed. When `false` the claim path
    /// skips tier bookkeeping entirely, so a vault with no ladder pays nothing
    /// per claim for the tier feature.
    tiers_active: bool,
}

/// Read all policy-level instance-storage keys once and return a
/// [`PolicyCache`]. Call this at the start of each entry point that
/// processes one or more refund claims so that `claim_single` never re-reads
/// the same keys.
///
/// The policy-contract addresses are cached as `Option`s and unwrapped at
/// their use sites, so `PolicyContractsNotConfigured` is still raised only
/// when the corresponding gate is actually active.
fn read_policy_cache(env: &Env) -> Result<PolicyCache, Error> {
    // Resolve the merchant fee ladder once. The effective fee and the
    // "is a ladder installed?" flag come from the same tier-state read, so a
    // vault without tiers pays one instance load per entry point — and nothing
    // per claim, since `claim_single` skips tier bookkeeping when there is no
    // ladder. With no ladder the flat `FeeBps` config applies, exactly as
    // before. Sharing the resolved fee across a batch also makes promotion
    // deterministic within a call: a rung crossed by claim N takes effect from
    // claim N+1 on.
    let tier_state = tiers::state(env);
    let fee_bps = match &tier_state {
        Some(state) => state.fee_bps,
        None => env.storage().instance().get(&DataKey::FeeBps).unwrap_or(0),
    };
    let tiers_active = tier_state.is_some();

    let refund_window = env
        .storage()
        .instance()
        .get(&DataKey::RefundWindow)
        .ok_or(Error::NotInitialized)?;

    let token_addr = env
        .storage()
        .instance()
        .get(&DataKey::Token)
        .ok_or(Error::NotInitialized)?;

    Ok(PolicyCache {
        refund_window,
        refund_deadline: env
            .storage()
            .instance()
            .get(&DataKey::RefundDeadline)
            .unwrap_or(0),
        time_policy_contract: env.storage().instance().get(&DataKey::TimePolicyContract),
        oracle_policy: env.storage().instance().get(&DataKey::OraclePolicy),
        vdf_delay: env
            .storage()
            .instance()
            .get(&DataKey::VdfDelay)
            .unwrap_or(0),
        vdf_policy_contract: env.storage().instance().get(&DataKey::VdfPolicyContract),
        token_addr,
        fee_bps,
        tiers_active,
    })
}

/// Shared single-claim logic used by [`RefundVault::refund`],
/// [`RefundVault::claim_batch`], and [`RefundVault::process_batch`].
///
/// The caller is responsible for the per-invocation concerns: acquiring the
/// reentrancy lock, checking `IsPaused`, and authorizing the merchant. This
/// function applies the claim itself — validations (amount, self-transfer,
/// legacy record, window, deadline, ceiling, float), fee split and transfers,
/// cumulative-record storage and TTL extension, and the [`RefundEvent`].
///
/// `cache` holds all policy-level state so that batch callers pay for
/// those storage reads once, not per claim.
///
/// The float is read from the token contract fresh on **every** call, so a
/// batch that overdraws the vault on a later claim fails there exactly as a
/// sequence of single refunds would.
fn claim_single(env: &Env, cache: &PolicyCache, claim: &RefundClaim) -> Result<(), Error> {
    if claim.amount <= 0 {
        return Err(Error::InvalidAmount);
    }

    if claim.recipient == env.current_contract_address() {
        return Err(Error::SelfTransfer);
    }

    // Legacy record: the payment was fully refunded under the single-refund
    // rule. Reject explicitly rather than mis-decoding the old shape.
    if env
        .storage()
        .persistent()
        .has(&DataKey::Refund(claim.payment_ref.clone()))
    {
        return Err(Error::ExceedsPayment);
    }

    // Refund policy gates (issue #129). The time gate (window + wall-clock
    // deadline) and the VDF gate (Wesolowski proof verification) are delegated
    // to the configured stateless policy contracts through the shared
    // `RefundPolicy` interface. The mirrors read below tell us *which* gates
    // are active and seed the params each policy contract decodes; the policy
    // contract performs the actual evaluation.
    //
    // The mirrors and the policy addresses come from `cache`, read once per
    // entry point, so a batch pays for those instance reads once rather than
    // once per claim.
    //
    // The delegation runs inside the reentrancy lock acquired by the caller
    // (`refund`, `claim_batch`, `process_batch`), so a policy contract MUST
    // NOT call back into any guarded vault entry point. Policies are pure.
    let window = cache.refund_window;
    let deadline = cache.refund_deadline;

    // Gate order preserves the historical error precedence: window, then
    // deadline, then (after the inline oracle gate) the VDF proof. The time
    // policy contract enforces the same window-then-deadline sub-order.
    if window > 0 || deadline > 0 {
        let contract = cache
            .time_policy_contract
            .clone()
            .ok_or(Error::PolicyContractsNotConfigured)?;
        let params = TimePolicyParams { window, deadline }.to_xdr(env);
        let ctx = PolicyContext {
            payment_ref: claim.payment_ref.clone(),
            amount: claim.amount,
            paid_at_ledger: claim.paid_at_ledger,
            current_ledger: env.ledger().sequence(),
            timestamp: env.ledger().timestamp(),
            vdf_proof: None,
        };
        RefundPolicyClient::new(env, &contract).evaluate(&params, &ctx);
    }

    // Dynamic oracle policy (issue: oracle aggregator): when configured,
    // refunds are only processed while the aggregated external feed satisfies
    // the condition (e.g. the asset price is below the SLA threshold). Fails
    // closed on a missing whitelist or all-stale data rather than guessing.
    // This runs inside the reentrancy lock acquired by the caller (`refund`,
    // `claim_batch`, `process_batch`), so a whitelisted oracle cannot
    // re-enter the vault from its `get_price` callback.
    if let Some(ref policy) = cache.oracle_policy {
        if !oracle::evaluate_policy(env, policy)? {
            return Err(Error::OraclePolicyDenied);
        }
    }

    // Claim cooldown: enforce a minimum wall-clock interval between
    // successive claims. A cooldown of `0` disables this protection. By
    // default the cooldown is global (one timestamp for the whole vault);
    // a future per-recipient design could use `UserLastClaim(Address)`.
    let cooldown: u64 = env
        .storage()
        .instance()
        .get(&DataKey::ClaimCooldown)
        .unwrap_or(0u64);
    if cooldown > 0 {
        let last: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::LastClaim)
            .unwrap_or(0u64);
        let now = env.ledger().timestamp();
        if now < last.saturating_add(cooldown) {
            return Err(Error::ClaimCooldownNotElapsed);
        }
    }

    // VDF delay (policy trigger, issue #138): when the policy carries a
    // configured delay, finalizing this refund requires a valid Wesolowski
    // proof that `vdf_delay` sequential squarings have genuinely elapsed. The
    // proof is verified by the stateless VDF policy contract the vault is
    // wired to. The delay is computational, so unlike the ledger window or the
    // wall-clock deadline above it cannot be shortened by a validator
    // controlling block timestamps or transaction ordering. The challenge is
    // derived from the payment ref (`sha256(payment_ref)`), binding the proof
    // to this payment and preventing replay across payments or across policy
    // changes.
    match (cache.vdf_delay, &claim.vdf_proof) {
        (0, None) => {}
        (0, Some(_)) => return Err(Error::VdfNotConfigured),
        (delay, proof) => {
            let contract = cache
                .vdf_policy_contract
                .clone()
                .ok_or(Error::PolicyContractsNotConfigured)?;
            let params = VdfPolicyParams { delay }.to_xdr(env);
            let ctx = PolicyContext {
                payment_ref: claim.payment_ref.clone(),
                amount: claim.amount,
                paid_at_ledger: claim.paid_at_ledger,
                current_ledger: env.ledger().sequence(),
                timestamp: env.ledger().timestamp(),
                vdf_proof: proof.clone(),
            };
            RefundPolicyClient::new(env, &contract).evaluate(&params, &ctx);
        }
    }

    // Ceiling check: cumulative refunds must not exceed the original amount.
    // The rule lives in `settlement::resolve_ceiling` so the live refund path
    // and `preview_settlement` cannot disagree about it.
    let (previous_refunded, record_ceiling) =
        settlement::resolve_ceiling(env, &claim.payment_ref, claim.amount, claim.payment_amount)?;

    // Token client: use the cached token address instead of reading from storage.
    let token_client = token::Client::new(env, &cache.token_addr);
    let balance = token_client.balance(&env.current_contract_address());
    // Deployed principal stays instantly redeemable: recall any shortfall
    // from the yield strategy before the float check (issue #415).
    let balance = strategy::ensure_liquidity(env, &token_client, balance, claim.amount)?;
    if balance < claim.amount {
        return Err(Error::InsufficientFloat);
    }

    // Fee: a fraction (basis points) of the claim is diverted to the fee
    // recipient; `recipient` receives the remainder. Total outflow is still
    // exactly `amount`, so the float check above and the ceiling check against
    // the payment amount are unchanged. The fee rounds *up* (the
    // fractional-token remainder goes to the protocol).
    let (fee, payout) = settlement::split_amount(claim.amount, cache.fee_bps);

    let fee_recipient = if fee > 0 {
        let r = active_fee_recipient(env)?;
        if r == env.current_contract_address() {
            return Err(Error::SelfTransfer);
        }
        Some(r)
    } else {
        None
    };

    token_client.transfer(&env.current_contract_address(), &claim.recipient, &payout);
    if let Some(r) = fee_recipient {
        token_client.transfer(&env.current_contract_address(), &r, &fee);
    }

    // Checked rather than bare: with `[profile.release]` setting
    // `overflow-checks = true` and `panic = "abort"`, a bare `+` here would
    // abort the host call. `add_amounts` maps to `Error::MathOverflow` instead
    // (issue #718).
    let cumulative_refunded = add_amounts(previous_refunded, claim.amount)?;
    let current_ledger = env.ledger().sequence();
    let record = RefundRecord {
        amount_refunded: cumulative_refunded,
        payment_amount: record_ceiling,
        paid_at_ledger: claim.paid_at_ledger,
        recipient: claim.recipient.clone(),
        ledger: current_ledger,
    };

    env.storage()
        .persistent()
        .set(&DataKey::RefundV2(claim.payment_ref.clone()), &record);

    // Update global last-claim timestamp when the claim succeeds.
    let now_ts = env.ledger().timestamp();
    env.storage().persistent().set(&DataKey::LastClaim, &now_ts);
    env.storage()
        .persistent()
        .extend_ttl(&DataKey::LastClaim, TTL_THRESHOLD, TTL_EXTEND);

    extend_instance_ttl(env, TTL_THRESHOLD, TTL_EXTEND);
    let extend_to = refund_record_ttl_extend_to(env, window, claim.paid_at_ledger);
    // Threshold == extend_to (not TTL_THRESHOLD): see
    // `refund_record_ttl_extend_to` for why a small fixed threshold makes
    // this a no-op on a freshly-written entry.
    env.storage().persistent().extend_ttl(
        &DataKey::RefundV2(claim.payment_ref.clone()),
        extend_to,
        extend_to,
    );

    let nonce = increment_nonce(env);

    RefundEvent {
        payment_ref: claim.payment_ref.clone(),
        amount: claim.amount,
        fee,
        cumulative_refunded,
        recipient: record.recipient,
        ledger: record.ledger,
        nonce,
    }
    .publish(env);

    // Merchant tier promotion: accrue the gross volume this claim settled and
    // promote the merchant if it crossed the next rung. This runs only after
    // the transfers and record write succeeded, so a claim that fails any gate
    // above never counts toward a promotion. Skipped entirely when the vault
    // has no ladder, so an untiered vault pays nothing extra per claim.
    if cache.tiers_active {
        tiers::on_settled(env, claim.amount);
    }

    Ok(())
}

/// Maximum number of refund requests allowed in a single `process_batch` call.
/// Bounds CPU and memory usage to ensure the transaction stays within Soroban
/// limits.
#[allow(dead_code)]
const MAX_REFUND_BATCH_SIZE: u32 = 100;

#[contract]
/// Refund vault contract for holding settlement funds and processing refunds.
pub struct RefundVault;

const INITIAL_STORAGE_VERSION: u32 = 1;

#[contractimpl]
impl RefundVault {
    /// Constructor-wired initialization (issue #129). Sets the merchant admin,
    /// settlement token, policy addresses, fee, refund window, deadline and VDF
    /// delay from the [`VaultInit`] struct in one call. There is no
    /// post-deployment `initialize` window; the factory (`deploy_v2`) wires
    /// these inputs, and a merchant must not be able to choose them after the
    /// vault exists.
    ///
    /// # Errors
    /// - `AlreadyInitialized`: If the vault is already initialized.
    pub fn __constructor(env: Env, init: VaultInit) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage()
            .instance()
            .set(&DataKey::Admin, &init.merchant);
        env.storage().instance().set(&DataKey::Token, &init.token);
        env.storage()
            .instance()
            .set(&DataKey::RefundWindow, &init.refund_window);
        env.storage()
            .instance()
            .set(&DataKey::RefundDeadline, &init.deadline);
        env.storage()
            .instance()
            .set(&DataKey::VdfDelay, &init.vdf_delay);
        env.storage()
            .instance()
            .set(&DataKey::FeeBps, &init.fee_bps);
        if let Some(recipient) = &init.fee_recipient {
            env.storage()
                .instance()
                .set(&DataKey::FeeRecipient, recipient);
        }
        if let Some(policy) = &init.time_policy {
            env.storage()
                .instance()
                .set(&DataKey::TimePolicyContract, policy);
        }
        if let Some(policy) = &init.vdf_policy {
            env.storage()
                .instance()
                .set(&DataKey::VdfPolicyContract, policy);
        }
        env.storage()
            .instance()
            .set(&DataKey::StorageVersion, &INITIAL_STORAGE_VERSION);

        // Issue #136: store the domain separator (a hash of this contract's
        // address) and initialise the monotonic nonce to 0.
        let contract_addr = env.current_contract_address();
        let addr_str = contract_addr.to_string();
        let separator: BytesN<32> = env
            .crypto()
            .sha256(&soroban_sdk::Bytes::from(addr_str))
            .to_bytes();
        env.storage()
            .instance()
            .set(&DataKey::DomainSeparator, &separator);
        env.storage().instance().set(&DataKey::Nonce, &0u64);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// The package version this contract was built from, the same value
    /// `contractmeta!` records. No auth: read-only, and callable before
    /// initialization, so a deployment can be checked against its source.
    pub fn get_version(env: Env) -> String {
        String::from_str(&env, env!("CARGO_PKG_VERSION"))
    }

    /// `initialize` alias of [`__constructor`](Self::__constructor) for
    /// environments where deploy-via-constructor is unavailable. Same
    /// [`VaultInit`] argument and identical behavior.
    pub fn initialize(env: Env, init: VaultInit) -> Result<(), Error> {
        Self::__constructor(env, init)
    }

    /// Domain separator for this vault instance (issue #136).
    pub fn get_domain_separator(env: Env) -> Result<BytesN<32>, Error> {
        env.storage()
            .instance()
            .get(&DataKey::DomainSeparator)
            .ok_or(Error::NotInitialized)
    }

    /// Current monotonic nonce (issue #136).
    pub fn get_nonce(env: Env) -> u64 {
        env.storage().instance().get(&DataKey::Nonce).unwrap_or(0)
    }

    /// Current replay-protection nonce for `caller` (issue #122): the expected
    /// `nonce` the caller's next `refund`/`claim_batch`/`process_batch` call
    /// must supply. `0` for a caller that has not yet made a successful claim.
    pub fn get_user_nonce(env: Env, caller: Address) -> u64 {
        current_user_nonce(&env, &caller)
    }

    /// Deposit a positive amount from the vault admin, optionally applying a coupon.
    ///
    /// # Errors
    /// - `Paused`: the vault is paused.
    /// - `InvalidAmount`: `amount` is not positive.
    /// - `NotInitialized`: the admin or settlement token is not configured.
    /// - `Unauthorized`: `from` is not the vault admin.
    /// - `CouponNotFound`: the supplied coupon ID does not exist.
    /// - Errors returned by the reentrancy guard or while applying the coupon.
    pub fn deposit(
        env: Env,
        from: Address,
        amount: i128,
        coupon_id: Option<u64>,
    ) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;

        ensure_not_paused(&env)?;

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        if from != admin {
            return Err(Error::Unauthorized);
        }
        admin.require_auth();

        let effective_amount = if let Some(id) = coupon_id {
            let rec = coupons::get_coupon(&env, id).ok_or(Error::CouponNotFound)?;
            let discount_bps = rec.discount_bps;
            let eff = coupons::apply_coupon(&env, &from, id, amount)?;
            CouponAppliedEvent {
                coupon_id: id,
                holder: from.clone(),
                original_amount: amount,
                effective_amount: eff,
                discount_bps,
            }
            .publish(&env);
            eff
        } else {
            amount
        };

        let token_address: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;
        let token_client = token::Client::new(&env, &token_address);
        let contract_addr = env.current_contract_address();
        token_client.transfer(&admin, &contract_addr, &effective_amount);

        let nonce = increment_nonce(&env);

        DepositEvent {
            from: from.clone(),
            amount: effective_amount,
            nonce,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Mint a new discount coupon NFT for `owner` (issue #453).
    pub fn mint_coupon(
        env: Env,
        coupon_id: u64,
        owner: Address,
        discount_bps: u32,
    ) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();

        coupons::mint_coupon(&env, coupon_id, owner, discount_bps)?;
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Read the coupon record for `coupon_id`, or `None` if it does not exist.
    pub fn get_coupon(env: Env, coupon_id: u64) -> Option<coupons::CouponRecord> {
        coupons::get_coupon(&env, coupon_id)
    }

    /// Replace the settlement token when the vault has no token balance.
    ///
    /// Requires authorization from the configured merchant.
    ///
    /// # Errors
    /// - `NotInitialized`: the vault admin is not configured.
    /// - `FloatNotEmpty`: the current settlement token balance is nonzero.
    pub fn set_token(env: Env, new_token: Address) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let current_token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;
        let token_client = token::Client::new(&env, &current_token);
        let balance = token_client.balance(&env.current_contract_address());
        if balance > 0 {
            return Err(Error::FloatNotEmpty);
        }

        env.storage().instance().set(&DataKey::Token, &new_token);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Escrow a Soroban NFT into the vault alongside the fungible float
    /// (issue #474). `merchant` (the vault admin) deposits `token_id` from
    /// `nft_contract` and binds it to `buyer`; only `buyer` may later redeem
    /// it via [`Self::refund_nft`], and only `merchant` may reclaim it via
    /// [`Self::claim_nft`].
    pub fn deposit_nft(
        env: Env,
        merchant: Address,
        buyer: Address,
        nft_contract: Address,
        token_id: u128,
    ) -> Result<(), Error> {
        nft_escrow::deposit(&env, &merchant, &buyer, &nft_contract, token_id)
    }

    /// Reclaim an escrowed NFT (cancellation / return). Callable only by the
    /// merchant who escrowed it. Returns the exact `token_id` released, so
    /// the returned asset is always the deposited one (issue #474).
    pub fn claim_nft(
        env: Env,
        merchant: Address,
        nft_contract: Address,
        token_id: u128,
    ) -> Result<u128, Error> {
        nft_escrow::claim(&env, &merchant, &nft_contract, token_id)
    }

    /// Refund an escrowed NFT to the buyer it was escrowed for. Callable only
    /// by that buyer. Returns the exact `token_id` released (issue #474).
    pub fn refund_nft(
        env: Env,
        buyer: Address,
        nft_contract: Address,
        token_id: u128,
    ) -> Result<u128, Error> {
        nft_escrow::refund(&env, &buyer, &nft_contract, token_id)
    }

    /// Read-only: the escrow record for `(nft_contract, token_id)`, or
    /// `None` if that NFT is not escrowed.
    pub fn get_nft_escrow(
        env: Env,
        nft_contract: Address,
        token_id: u128,
    ) -> Option<nft_escrow::NftEscrowRecord> {
        nft_escrow::get(&env, &nft_contract, token_id)
    }

    /// Refund part (or all) of an original payment.
    ///
    /// `payment_amount` is the original amount and therefore the hard ceiling
    /// on cumulative refunds; like `paid_at_ledger` it is supplied on every
    /// call, so the ceiling never depends on partial bookkeeping. The window is
    /// evaluated against `paid_at_ledger`, so a partial never extends it. Thin
    /// wrapper around the same claim path as [`RefundVault::claim_batch`].
    ///
    /// Storage note (#99): a legacy single-refund `Refund` key still denotes a
    /// fully-refunded payment and is rejected with [`Error::ExceedsPayment`]
    /// rather than misread.
    pub fn refund(
        env: Env,
        payment_ref: BytesN<32>,
        recipient: Address,
        amount: i128,
        paid_at_ledger: u32,
        payment_amount: i128,
        vdf_proof: Option<BytesN<256>>,
        nonce: u64,
    ) -> Result<(), Error> {
        // Argument validation runs before any payment gate (reentrancy lock,
        // pause check, authorization) so an invalid request is rejected without
        // touching contract state or consuming a nonce.
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        if recipient == env.current_contract_address() {
            return Err(Error::SelfTransfer);
        }

        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;

        ensure_not_paused(&env)?;

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        check_and_bump_user_nonce(&env, &merchant, nonce)?;

        let claim = RefundClaim {
            payment_ref,
            recipient,
            amount,
            paid_at_ledger,
            payment_amount,
            vdf_proof,
        };
        let cache = read_policy_cache(&env)?;
        claim_single(&env, &cache, &claim)?;

        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Refund multiple claims in a single transaction.
    ///
    /// Each element is processed in order with exactly the same logic as
    /// [`RefundVault::refund`], so the batch shares one merchant authorization
    /// and one reentrancy lock; unrelated refs are independent, and repeated
    /// refs accumulate against the same ceiling. The float is re-read per
    /// element, so a batch cannot overdraw the vault more than the equivalent
    /// sequence of single refunds.
    ///
    /// Atomic: a failing element's error reverts the whole invocation, token
    /// transfers and events included. An empty `claims` vector is a no-op.
    pub fn claim_batch(env: Env, claims: Vec<RefundClaim>, nonce: u64) -> Result<(), Error> {
        if claims.len() > MAX_BATCH_SIZE {
            return Err(Error::BatchTooLarge);
        }

        // Argument validation runs before any payment gate so an invalid request
        // is rejected without touching contract state or consuming a nonce.
        for claim in claims.iter() {
            if claim.amount <= 0 {
                return Err(Error::InvalidAmount);
            }
            if claim.recipient == env.current_contract_address() {
                return Err(Error::SelfTransfer);
            }
        }

        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;

        ensure_not_paused(&env)?;

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        check_and_bump_user_nonce(&env, &merchant, nonce)?;

        // Policy context is read once before the loop, not per item.
        let cache = read_policy_cache(&env)?;
        for claim in claims.iter() {
            claim_single(&env, &cache, &claim)?;
        }
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Refund part (or all) of an upto payment verified on-chain.
    ///
    /// Design choice: Best-effort execution model with per-item result booleans.
    /// Each refund is processed with exactly the same per-claim logic as
    /// [`RefundVault::refund`] (via the shared `claim_single` helper), so the
    /// pause, auth, window, deadline, ceiling, float, and fee checks all apply
    /// per item. If an individual refund fails (e.g. `ExceedsPayment` or
    /// `WindowExpired`), it records `false` for that item and continues
    /// processing subsequent items rather than aborting the entire batch. This
    /// allows valid refunds in a multi-item batch to complete successfully.
    ///
    /// Unlike [`RefundVault::claim_batch`], this is *not* atomic: a failing
    /// item does not roll back the others, and no reentrancy lock is held, so
    /// callers that require all-or-nothing semantics should use `claim_batch`.
    pub fn process_batch(
        env: Env,
        refunds: Vec<RefundParam>,
        nonce: u64,
    ) -> Result<Vec<bool>, Error> {
        if refunds.len() > MAX_BATCH_SIZE {
            return Err(Error::BatchTooLarge);
        }

        ensure_not_paused(&env)?;

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        // An empty batch is a no-op; return before touching any state so the
        // caller can probe auth without paying for state loads or consuming a
        // nonce.
        if refunds.is_empty() {
            return Ok(Vec::new(&env));
        }

        check_and_bump_user_nonce(&env, &merchant, nonce)?;

        // The loop below only touches per-payment storage and performs the
        // transfers; each item runs the identical per-claim logic as `refund`.
        // Policy context is read once before the loop, not per item.
        let cache = read_policy_cache(&env)?;
        let mut payment_refs: Vec<BytesN<32>> = Vec::new(&env);
        let mut results = Vec::new(&env);
        for item in refunds.into_iter() {
            let payment_ref = item.payment_ref;
            payment_refs.push_back(payment_ref.clone());
            let claim = RefundClaim {
                payment_ref,
                recipient: item.recipient,
                amount: item.amount,
                paid_at_ledger: item.paid_at_ledger,
                payment_amount: item.payment_amount,
                vdf_proof: item.vdf_proof,
            };
            results.push_back(claim_single(&env, &cache, &claim).is_ok());
        }

        BatchRefundEvent {
            payment_refs,
            results: results.clone(),
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(results)
    }

    /// Withdraw a positive amount to `to`, recalling strategy funds if needed.
    ///
    /// Requires authorization from the configured merchant and an unpaused vault.
    ///
    /// # Errors
    /// - `Paused`: the vault is paused.
    /// - `InvalidAmount`: `amount` is not positive.
    /// - `SelfTransfer`: `to` is the vault contract itself.
    /// - `NotInitialized`: the merchant or settlement token is not configured.
    /// - `InsufficientFloat`: available and recalled funds do not cover `amount`.
    /// - Errors returned by the reentrancy guard or while ensuring liquidity.
    pub fn withdraw(env: Env, amount: i128, to: Address) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;

        ensure_not_paused(&env)?;

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        if to == env.current_contract_address() {
            return Err(Error::SelfTransfer);
        }

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let token_address: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;
        let token_client = token::Client::new(&env, &token_address);

        // Recall deployed principal if the liquid float cannot cover this
        // withdrawal (issue #415).
        let contract_balance = token_client.balance(&env.current_contract_address());
        let contract_balance =
            strategy::ensure_liquidity(&env, &token_client, contract_balance, amount)?;

        if contract_balance < amount {
            return Err(Error::InsufficientFloat);
        }

        token_client.transfer(&env.current_contract_address(), &to, &amount);

        let nonce = increment_nonce(&env);

        WithdrawEvent {
            to: to.clone(),
            amount,
            nonce,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Propose a new refund policy: a window (in ledgers), a wall-clock
    /// deadline (Unix timestamp, `0` = no deadline), and a VDF delay in
    /// squarings (`0` = no VDF proof required, see `vdf` module docs). The
    /// change is not applied immediately; the admin must call `execute_policy`
    /// after the timelock (17,280 ledgers, ~24 hours) has elapsed. Proposing a
    /// new policy overwrites any existing pending proposal.
    pub fn propose_policy(
        env: Env,
        ledgers: u32,
        deadline: u64,
        vdf_delay: u32,
    ) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let current_ledger = env.ledger().sequence();
        let proposal = PolicyProposal {
            window: ledgers,
            deadline,
            vdf_delay,
            proposed_at_ledger: current_ledger,
        };

        env.storage()
            .instance()
            .set(&DataKey::PendingPolicy, &proposal);

        PolicyProposedEvent {
            window: ledgers,
            deadline,
            proposed_at_ledger: current_ledger,
            execute_after_ledger: current_ledger + POLICY_TIMELOCK,
        }
        .publish(&env);

        Ok(())
    }

    /// Execute a pending policy change. Fails if no policy is pending or if
    /// the timelock has not yet expired. Applies both the new window and the
    /// new deadline.
    pub fn execute_policy(env: Env) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let proposal: PolicyProposal = env
            .storage()
            .instance()
            .get(&DataKey::PendingPolicy)
            .ok_or(Error::NoPendingPolicy)?;

        let current_ledger = env.ledger().sequence();
        if current_ledger < proposal.proposed_at_ledger + POLICY_TIMELOCK {
            return Err(Error::TimelockNotExpired);
        }

        // Any gate the proposal activates must have a policy contract to
        // delegate to. Fail here — at admin-facing, timelocked policy
        // execution — rather than silently deploying a vault whose claims
        // brick with `PolicyContractsNotConfigured`.
        if (proposal.window > 0 || proposal.deadline > 0)
            && !env.storage().instance().has(&DataKey::TimePolicyContract)
        {
            return Err(Error::PolicyContractsNotConfigured);
        }
        if proposal.vdf_delay > 0 && !env.storage().instance().has(&DataKey::VdfPolicyContract) {
            return Err(Error::PolicyContractsNotConfigured);
        }

        env.storage()
            .instance()
            .set(&DataKey::RefundWindow, &proposal.window);
        env.storage()
            .instance()
            .set(&DataKey::RefundDeadline, &proposal.deadline);
        env.storage()
            .instance()
            .set(&DataKey::VdfDelay, &proposal.vdf_delay);
        env.storage().instance().remove(&DataKey::PendingPolicy);

        PolicyExecutedEvent {
            window: proposal.window,
            deadline: proposal.deadline,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Reads the policy proposal that is waiting out its timelock, if any.
    /// Read-only and unauthenticated. Returns `None` when nothing was ever
    /// proposed and again after `execute_policy` runs, which removes the
    /// entry once the new values are applied.
    pub fn get_pending_policy(env: Env) -> Option<PolicyProposal> {
        env.storage().instance().get(&DataKey::PendingPolicy)
    }

    /// The timelock every policy change must sit out before it can be
    /// executed, in ledgers: `POLICY_TIMELOCK`, 17,280, about 24 hours at
    /// ~5 s/ledger. Infallible — it reads a compile-time constant, not storage.
    pub fn get_policy_timelock() -> u32 {
        POLICY_TIMELOCK
    }

    /// Reads the v2 refund record stored under `payment_ref`, or `None` when
    /// the vault holds no record for that reference. Read-only and
    /// unauthenticated; the caller checks the record's own state fields.
    pub fn get_refund(env: Env, payment_ref: BytesN<32>) -> Option<RefundRecord> {
        env.storage()
            .persistent()
            .get(&DataKey::RefundV2(payment_ref))
    }

    /// Admin setter: store `contract` under the instance `SettlementContract`
    /// key, overwriting any previous value. Pre-condition: the vault has an
    /// `Admin` in instance storage, else `Error::NotInitialized`, and that
    /// admin must authorize (an unauthorized call traps in `require_auth`
    /// rather than returning an `Error`). Extends the instance TTL. No code in
    /// this crate reads the key back, so this records the intended settlement
    /// contract rather than changing how a refund is settled.
    pub fn set_settlement_contract(env: Env, contract: Address) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        env.storage()
            .instance()
            .set(&DataKey::SettlementContract, &contract);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Admin setter: configure the minimum seconds between successive claims
    /// for the same recipient. `0` disables the cooldown.
    pub fn set_claim_cooldown(env: Env, cooldown_secs: u64) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        env.storage()
            .instance()
            .set(&DataKey::ClaimCooldown, &cooldown_secs);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// The minimum seconds between successive claims by the same recipient, as
    /// written by `set_claim_cooldown`. Read-only; returns `0` when no value
    /// has ever been set, which is the same value that disables the cooldown.
    pub fn get_claim_cooldown(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::ClaimCooldown)
            .unwrap_or(0u64)
    }

    /// Returns the minimum commit-reveal delay in ledgers (read-only).
    pub fn get_commit_min_delay() -> u32 {
        COMMIT_MIN_DELAY_LEDGERS
    }

    /// Returns the pending commit-reveal commitment recorded under
    /// `commitment_hash`, if any (read-only).
    pub fn get_commit(env: Env, commitment_hash: BytesN<32>) -> Option<CommitRecord> {
        env.storage()
            .persistent()
            .get(&DataKey::Commit(commitment_hash))
    }

    // ── Commit-reveal (issue #128) ────────────────────────────────────────

    /// Commit to a hashed intended sensitive action (a refund claim or a
    /// policy update) before its plaintext is revealed.
    ///
    /// Front-running protection: some vault operations (`refund`,
    /// `claim_batch`, `propose_policy`) are visible in the mempool, so a
    /// validator or bot could observe the merchant's transaction and submit a
    /// competing one with a higher fee, reordering the pool. A commit-reveal
    /// scheme breaks that: the merchant first submits only `commitment_hash`
    /// (SHA-256 of the plaintext action) under a symbolic `operation`, waits
    /// `COMMIT_MIN_DELAY_LEDGERS` ledgers, then reveals the plaintext. Until
    /// the reveal, no one — a would-be front-runner included — can learn the
    /// intended action from the commitment, and a bare commit (no reveal) has
    /// no effect on the vault.
    ///
    /// Only the merchant may commit. A commitment is bound to `operation` and
    /// to the committing merchant, is single-use, and cannot be created twice
    /// under the same `commitment_hash` while pending (`CommitAlreadyExists`).
    pub fn commit(env: Env, operation: Symbol, commitment_hash: BytesN<32>) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        // A commitment hash is unique per pending intent; a duplicate means a
        // previously-committed action is still awaiting its reveal.
        if env
            .storage()
            .persistent()
            .has(&DataKey::Commit(commitment_hash.clone()))
        {
            return Err(Error::CommitAlreadyExists);
        }

        let committed_at_ledger = env.ledger().sequence();
        let record = CommitRecord {
            caller: merchant,
            operation: operation.clone(),
            committed_at_ledger,
        };
        env.storage()
            .persistent()
            .set(&DataKey::Commit(commitment_hash.clone()), &record);
        // A commitment must live at least until its reveal, which is
        // guaranteed to be at least COMMIT_MIN_DELAY_LEDGERS later. Keep it
        // live with the standard extension budget so nothing expires mid-flow.
        env.storage().persistent().extend_ttl(
            &DataKey::Commit(commitment_hash.clone()),
            TTL_THRESHOLD,
            TTL_EXTEND,
        );
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        CommitEvent {
            operation,
            commitment_hash,
            reveal_at_ledger: committed_at_ledger + COMMIT_MIN_DELAY_LEDGERS,
        }
        .publish(&env);

        Ok(())
    }

    /// Reveal the plaintext behind a previously-committed action, executing
    /// the front-running-protected step.
    ///
    /// Must be called by the same merchant who committed, with the same
    /// `operation`, at least `COMMIT_MIN_DELAY_LEDGERS` ledgers after the
    /// commit. `plaintext` is the data that hashes to the committed
    /// `commitment_hash`; the contract re-derives the hash and rejects a
    /// mismatch with [`Error::CommitMismatch`]. On success the commitment is
    /// consumed (single-use) and `CommitRevealedEvent` is emitted, so the
    /// revealed (now-public) action is bound to this merchant in a
    /// deterministic, order-stable way.
    ///
    /// The caller is responsible for authorising the actual action; this entry
    /// point only guards *when* and *by whom* the plaintext may be surfaced.
    pub fn reveal(
        env: Env,
        operation: Symbol,
        commitment_hash: BytesN<32>,
        plaintext: Bytes,
    ) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let record: CommitRecord = env
            .storage()
            .persistent()
            .get(&DataKey::Commit(commitment_hash.clone()))
            .ok_or(Error::NoCommit)?;
        if record.caller != merchant {
            return Err(Error::Unauthorized);
        }
        if record.operation != operation {
            return Err(Error::CommitOperationMismatch);
        }

        // Re-derive the commitment from the revealed plaintext and verify it
        // matches the hash committed earlier.
        let digest = env.crypto().sha256(&plaintext).to_bytes();
        if digest != commitment_hash {
            return Err(Error::CommitMismatch);
        }

        // Enforce the minimum ledger delay between commit and reveal.
        let current_ledger = env.ledger().sequence();
        if current_ledger < record.committed_at_ledger + COMMIT_MIN_DELAY_LEDGERS {
            return Err(Error::CommitDelayNotElapsed);
        }

        // Consume the commitment: single-use.
        env.storage()
            .persistent()
            .remove(&DataKey::Commit(commitment_hash.clone()));
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        CommitRevealedEvent {
            operation,
            commitment_hash,
            ledger: current_ledger,
        }
        .publish(&env);

        Ok(())
    }

    // ── Oracle aggregation ────────────────────────────────────────────────

    /// Whitelist an oracle contract implementing the [`oracle::Oracle`]
    /// interface. Only callable by the merchant. The aggregator queries every
    /// whitelisted oracle and takes the median of the fresh values, so a
    /// single provider can never unilaterally move the aggregated price.
    pub fn add_oracle(env: Env, oracle: Address) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let mut oracles: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::Oracles)
            .unwrap_or_else(|| Vec::new(&env));
        if oracles.contains(&oracle) {
            return Err(Error::OracleAlreadyAdded);
        }
        oracles.push_back(oracle);
        env.storage().instance().set(&DataKey::Oracles, &oracles);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Returns the persisted storage layout version. Legacy deployments that
    /// predate this marker are treated as version 1.
    pub fn get_storage_version(env: Env) -> Result<u32, Error> {
        if !env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::NotInitialized);
        }
        env.storage()
            .instance()
            .get(&DataKey::StorageVersion)
            .ok_or(Error::NotInitialized)
            .or(Ok(INITIAL_STORAGE_VERSION))
    }

    /// Marks a completed, resumable state migration and records its target
    /// layout version. This must be called before the WASM upgrade so the
    /// migration marker survives the code handoff.
    pub fn migrate_state(env: Env, target_version: u32) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();

        let current = env
            .storage()
            .instance()
            .get(&DataKey::StorageVersion)
            .unwrap_or(INITIAL_STORAGE_VERSION);
        if target_version <= current {
            return Err(Error::InvalidMigrationVersion);
        }

        // Optional fields introduced by later layouts deliberately use their
        // existing defaults. Writing the marker last makes the operation
        // resumable and prevents a partial migration from being reported as
        // complete.
        env.storage()
            .instance()
            .set(&DataKey::StorageVersion, &target_version);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Performs the code handoff after `migrate_state` has completed.
    /// `wasm_hash` must refer to a WASM already uploaded to the network.
    pub fn upgrade_wasm(env: Env, wasm_hash: BytesN<32>) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        env.deployer()
            .update_current_contract(ContractExecutable::Wasm(wasm_hash));
        Ok(())
    }

    /// Returns the payment token address, or `NotInitialized` if the vault
    /// has not been initialized.
    pub fn get_token(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)
    }

    /// Remove an oracle from the whitelist. Only callable by the merchant.
    pub fn remove_oracle(env: Env, oracle: Address) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let mut oracles: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::Oracles)
            .ok_or(Error::NoOraclesConfigured)?;
        let index = oracles
            .first_index_of(&oracle)
            .ok_or(Error::OracleNotFound)?;
        let _ = oracles.remove(index);
        env.storage().instance().set(&DataKey::Oracles, &oracles);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Returns the policy's VDF delay in squarings (read-only). `0` means no
    /// VDF proof is required to finalize refunds.
    pub fn get_vdf_delay(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::VdfDelay)
            .unwrap_or(0)
    }

    // ── Refund policy contract wiring (issue #129) ─────────────────────────

    /// Wires (or clears) the stateless time-policy contract this vault
    /// delegates its window + deadline gate to. Admin-only. Direct
    /// (non-factory) deployments must call this before proposing a policy
    /// that activates the time gate; factory deployments get it from
    /// `VaultInit` at construction.
    pub fn set_time_policy_contract(env: Env, address: Option<Address>) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();
        match address {
            Some(policy) => env
                .storage()
                .instance()
                .set(&DataKey::TimePolicyContract, &policy),
            None => env
                .storage()
                .instance()
                .remove(&DataKey::TimePolicyContract),
        }
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Wires (or clears) the stateless VDF-policy contract this vault
    /// delegates its Wesolowski proof gate to. Admin-only. See
    /// [`Self::set_time_policy_contract`].
    pub fn set_vdf_policy_contract(env: Env, address: Option<Address>) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();
        match address {
            Some(policy) => env
                .storage()
                .instance()
                .set(&DataKey::VdfPolicyContract, &policy),
            None => env.storage().instance().remove(&DataKey::VdfPolicyContract),
        }
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Returns the configured stateless time-policy contract address, if any.
    pub fn get_time_policy_contract(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::TimePolicyContract)
    }

    /// Returns the configured stateless VDF-policy contract address, if any.
    pub fn get_vdf_policy_contract(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::VdfPolicyContract)
    }

    // ── Fee configuration ──────────────────────────────────────────────────

    /// Returns the refund fee in basis points (1 bp = 0.01%). `0` means no
    /// fee is charged. Read-only.
    pub fn get_fee_bps(env: Env) -> u32 {
        env.storage().instance().get(&DataKey::FeeBps).unwrap_or(0)
    }

    /// Returns the configured merchant admin address. Read-only; fails with
    /// `NotInitialized` before `initialize`.
    pub fn get_admin(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)
    }

    /// Returns the refund policy window in ledgers (read-only). `0` means the
    /// refund window is disabled (no time limit).
    pub fn get_refund_window(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::RefundWindow)
            .unwrap_or(0)
    }

    /// Returns whether operations are currently paused (read-only). Missing
    /// admin (uninitialized) reports `NotInitialized`; once initialized,
    /// pauses are `false` by default.
    pub fn is_paused(env: Env) -> Result<bool, Error> {
        if !env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::NotInitialized);
        }
        Ok(env
            .storage()
            .instance()
            .get(&DataKey::IsPaused)
            .unwrap_or(false))
    }

    /// Returns the configured policy deadline as a Unix timestamp (`0` = no
    /// deadline, read-only).
    pub fn get_refund_deadline(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::RefundDeadline)
            .unwrap_or(0)
    }

    /// Returns the configured fee recipient, if any (read-only; falls back to
    /// the merchant at claim time).
    pub fn get_fee_recipient(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::FeeRecipient)
    }

    /// Returns the oracle whitelist, in insertion order (read-only).
    pub fn get_oracles(env: Env) -> Vec<Address> {
        env.storage()
            .instance()
            .get(&DataKey::Oracles)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Sets the refund fee rate in basis points (0–10_000, default 0).
    /// Merchant auth. Emits a [`FeeConfigUpdatedEvent`].
    pub fn set_fee_bps(env: Env, bps: u32) -> Result<(), Error> {
        if bps > 10_000 {
            return Err(Error::InvalidRatio);
        }
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        env.storage().instance().set(&DataKey::FeeBps, &bps);

        FeeConfigUpdatedEvent {
            field: Symbol::new(&env, "fee_bps"),
            fee_bps: bps,
            fee_recipient: active_fee_recipient(&env)?,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Admin setter: move the address fees accrue to, replacing the recipient
    /// captured at initialization. Returns `Error::SelfTransfer` before any
    /// auth if `recipient` is this contract, and `Error::NotInitialized` when
    /// the vault has no `Admin`; the admin must authorize otherwise. Publishes
    /// `FeeConfigUpdatedEvent` with `field` set to "fee_recipient".
    pub fn set_fee_recipient(env: Env, recipient: Address) -> Result<(), Error> {
        if recipient == env.current_contract_address() {
            return Err(Error::SelfTransfer);
        }
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        env.storage()
            .instance()
            .set(&DataKey::FeeRecipient, &recipient);

        FeeConfigUpdatedEvent {
            field: Symbol::new(&env, "fee_recipient"),
            fee_bps: env.storage().instance().get(&DataKey::FeeBps).unwrap_or(0),
            fee_recipient: recipient,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Aggregate the current value of `feed_id` across the whitelisted
    /// oracles: the median of the fresh (non-stale) reported values.
    ///
    /// Read-only, so it is safe to call from an indexer or a wallet.
    /// `max_staleness_ledgers` is the caller's freshness bound for this
    /// query (`0` = never stale).
    pub fn get_median_price(
        env: Env,
        feed_id: BytesN<32>,
        max_staleness_ledgers: u32,
    ) -> Result<i128, Error> {
        oracle::median_price(&env, &feed_id, max_staleness_ledgers)
    }

    /// Install (or replace) the dynamic oracle policy gating refunds. Only
    /// callable by the merchant. Once set, `refund` and `process_batch` only
    /// pay out while the aggregated feed satisfies the policy's condition.
    pub fn set_oracle_policy(env: Env, policy: oracle::OraclePolicy) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        env.storage()
            .instance()
            .set(&DataKey::OraclePolicy, &policy);

        OraclePolicySetEvent {
            feed_id: policy.feed_id.clone(),
            threshold: policy.threshold,
            refund_when_below: policy.refund_when_below,
            max_staleness_ledgers: policy.max_staleness_ledgers,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Remove the dynamic oracle policy, restoring purely time-window-based
    /// refunds. Only callable by the merchant.
    pub fn clear_oracle_policy(env: Env) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let policy: oracle::OraclePolicy = env
            .storage()
            .instance()
            .get(&DataKey::OraclePolicy)
            .ok_or(Error::NoOraclePolicy)?;
        env.storage().instance().remove(&DataKey::OraclePolicy);

        OraclePolicyClearedEvent {
            feed_id: policy.feed_id,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Read-only: the currently installed oracle policy, if any.
    pub fn get_oracle_policy(env: Env) -> Option<oracle::OraclePolicy> {
        env.storage().instance().get(&DataKey::OraclePolicy)
    }

    // ── Yield strategy management ──────────────────────────────────────────
    //
    // Issue #131: yield-related storage keys are kept in **Persistent**
    // storage rather than Instance storage. Non-yield calls (deposit,
    // refund, withdraw, pause, unpause, admin transfer) never touch these
    // keys, so moving them out of Instance reduces the read/write byte
    // cost of every non-yield invocation. Persistent entries are extended
    // with the standard TTL budget after every write.

    /// Register an external yield strategy contract. Only callable by admin.
    ///
    /// The strategy must first be whitelisted with
    /// [`RefundVault::approve_yield_strategy`] (`StrategyNotApproved`
    /// otherwise), and a different strategy cannot replace one that still
    /// holds deployed principal (`StrategyHasPrincipal`).
    pub fn set_yield_strategy(env: Env, strategy: Address) -> Result<(), Error> {
        strategy::set_active(&env, strategy)?;
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Add a yield strategy to the admin-approved whitelist (issue #415).
    pub fn approve_yield_strategy(env: Env, strategy: Address) -> Result<(), Error> {
        strategy::approve(&env, strategy)?;
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Remove a yield strategy from the whitelist (issue #415). Revoking the
    /// active strategy also unregisters it and requires its principal to have
    /// been fully recalled first (`StrategyHasPrincipal`).
    pub fn revoke_yield_strategy(env: Env, strategy: Address) -> Result<(), Error> {
        strategy::revoke(&env, strategy)?;
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Read-only: whether `strategy` is on the whitelist.
    pub fn is_strategy_approved(env: Env, strategy: Address) -> bool {
        strategy::is_approved(&env, &strategy)
    }

    /// Set the address that receives harvested yield: the protocol treasury
    /// or a merchant rebate pool (issue #415). Admin only.
    pub fn set_yield_recipient(env: Env, recipient: Address) -> Result<(), Error> {
        strategy::set_recipient(&env, recipient)?;
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Read-only: the yield recipient (the merchant when none is configured).
    pub fn get_yield_recipient(env: Env) -> Result<Address, Error> {
        strategy::recipient(&env)
    }

    /// Pay all harvested yield to the yield recipient (issue #415). Admin
    /// only. Returns the amount distributed.
    pub fn distribute_yield(env: Env) -> Result<i128, Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;
        ensure_not_paused(&env)?;
        let amount = strategy::distribute(&env)?;
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(amount)
    }

    /// Recall **all** deployed principal from the active strategy (issue
    /// #415). Admin only. Unlike the other yield entry points this works
    /// while the vault is paused, so capital can always be brought home.
    /// Returns the principal recalled.
    pub fn emergency_exit_yield(env: Env) -> Result<i128, Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;
        let principal = strategy::emergency_exit(&env)?;
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(principal)
    }

    /// Set the minimum reserve ratio in basis points (1 bp = 0.01%).
    /// E.g., 2000 = 20% of total vault value must remain as liquid token balance.
    ///
    /// Rejects `InvalidRatio` when the new reserve and the already-stored
    /// deployment ceiling cannot both be honoured (issue #965).
    pub fn set_reserve_ratio(env: Env, basis_points: u32) -> Result<(), Error> {
        if basis_points > 10_000 {
            return Err(Error::InvalidRatio);
        }

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let max_deploy: Option<u32> = env.storage().persistent().get(&DataKey::MaxDeployRatio);
        ratios_compatible(Some(basis_points), max_deploy)?;

        env.storage()
            .persistent()
            .set(&DataKey::ReserveRatio, &basis_points);
        persist_yield_ttl(&env, &DataKey::ReserveRatio);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Set the maximum deployment ratio in basis points.
    /// E.g., 8000 = at most 80% of total vault value can be deployed to yield.
    ///
    /// Rejects `InvalidRatio` when the new ceiling and the already-stored
    /// reserve ratio cannot both be honoured (issue #965).
    pub fn set_max_deploy_ratio(env: Env, basis_points: u32) -> Result<(), Error> {
        if basis_points > 10_000 {
            return Err(Error::InvalidRatio);
        }

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let reserve: Option<u32> = env.storage().persistent().get(&DataKey::ReserveRatio);
        ratios_compatible(reserve, Some(basis_points))?;

        env.storage()
            .persistent()
            .set(&DataKey::MaxDeployRatio, &basis_points);
        persist_yield_ttl(&env, &DataKey::MaxDeployRatio);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Deploy idle vault tokens into the registered yield strategy.
    ///
    /// Enforces:
    /// - Strategy must be configured
    /// - Amount must be positive
    /// - Post-deployment liquid balance >= reserve_ratio * total_value
    /// - Total deployed <= max_deploy_ratio * total_value
    pub fn deploy_to_yield(env: Env, amount: i128) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;

        ensure_not_paused(&env)?;

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let strategy: Address = env
            .storage()
            .persistent()
            .get(&DataKey::YieldStrategy)
            .ok_or(Error::StrategyNotSet)?;
        if !strategy::is_approved(&env, &strategy) {
            return Err(Error::StrategyNotApproved);
        }
        // Re-check the interface before any tokens leave the vault, so a
        // whitelisted address that no longer (or never did) implement the
        // strategy interface cannot trap the transferred float.
        strategy::validate_interface(&env, &strategy)?;

        let token_addr: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;
        let token_client = token::Client::new(&env, &token_addr);
        let token_balance = token_client.balance(&env.current_contract_address());

        if token_balance < amount {
            return Err(Error::InsufficientFloat);
        }

        let deployed: i128 = env
            .storage()
            .persistent()
            .get(&DataKey::DeployedPrincipal)
            .unwrap_or(0);
        let harvested: i128 = env
            .storage()
            .persistent()
            .get(&DataKey::HarvestedYield)
            .unwrap_or(0);

        // total_value = liquid tokens + deployed principal
        // (harvested yield has already been transferred to the vault and is part of token_balance,
        //  but it belongs to the operator, not the principal pool — subtract it)
        // Checked rather than bare: an overflowing `+`/`-` here would abort
        // the host call under the release profile's overflow checks.
        // `add_amounts`/`sub_amounts` map to `Error::MathOverflow` instead
        // (issue #719).
        let total_value = sub_amounts(add_amounts(token_balance, deployed)?, harvested)?;

        // Reserve check: after deployment, liquid tokens must cover the reserve.
        let reserve_ratio: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::ReserveRatio)
            .unwrap_or(0);
        let post_deploy_balance = token_balance - amount;
        // Checked ratio: the intermediate product is what can overflow.
        let reserve_required = mul_ratio(total_value, reserve_ratio as i128, 10_000)?;
        if post_deploy_balance < reserve_required {
            return Err(Error::InsufficientReserve);
        }

        // Max deployment check.
        let max_deploy_ratio: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::MaxDeployRatio)
            .unwrap_or(10_000);
        let post_deploy_total = add_amounts(deployed, amount)?;
        let max_deploy = mul_ratio(total_value, max_deploy_ratio as i128, 10_000)?;
        if post_deploy_total > max_deploy {
            return Err(Error::DeploymentExceedsMax);
        }

        // Transfer tokens to strategy, then notify the strategy of the deposit
        // (it needs to record the principal so it can return it on withdrawal).
        token_client.transfer(&env.current_contract_address(), &strategy, &amount);
        let strategy_client = YieldStrategyClient::new(&env, &strategy);
        strategy_client.deposit(&amount);

        env.storage()
            .persistent()
            .set(&DataKey::DeployedPrincipal, &post_deploy_total);
        persist_yield_ttl(&env, &DataKey::DeployedPrincipal);

        let nonce = increment_nonce(&env);

        YieldDeployedEvent {
            strategy,
            amount,
            nonce,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Withdraw principal from the yield strategy. The strategy returns the requested
    /// principal plus any proportional accrued yield.
    ///
    /// `principal` is the amount of originally-deployed principal to reclaim.
    pub fn withdraw_from_yield(env: Env, principal: i128) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;

        ensure_not_paused(&env)?;

        if principal <= 0 {
            return Err(Error::InvalidAmount);
        }

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let strategy: Address = env
            .storage()
            .persistent()
            .get(&DataKey::YieldStrategy)
            .ok_or(Error::StrategyNotSet)?;

        // Books the principal/yield split and emits `YieldWithdrawnEvent`,
        // cross-checking the strategy's report against the actual token
        // balance delta (issue #415).
        strategy::recall_principal(&env, &strategy, principal)?;

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Harvest accrued yield from the strategy without touching deployed principal.
    /// Yield tokens are transferred to the vault and tracked for operator withdrawal.
    pub fn harvest_yield(env: Env) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;

        ensure_not_paused(&env)?;

        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        let strategy: Address = env
            .storage()
            .persistent()
            .get(&DataKey::YieldStrategy)
            .ok_or(Error::StrategyNotSet)?;

        let strategy_client = YieldStrategyClient::new(&env, &strategy);
        let yield_amount = strategy_client.harvest();

        if yield_amount <= 0 {
            return Err(Error::NothingToHarvest);
        }

        let harvested: i128 = env
            .storage()
            .persistent()
            .get(&DataKey::HarvestedYield)
            .unwrap_or(0);
        let total_harvested = add_amounts(harvested, yield_amount)?;
        env.storage()
            .persistent()
            .set(&DataKey::HarvestedYield, &total_harvested);
        persist_yield_ttl(&env, &DataKey::HarvestedYield);

        let nonce = increment_nonce(&env);

        YieldHarvestedEvent {
            amount: yield_amount,
            nonce,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Read-only: returns current yield strategy state.
    pub fn get_yield_info(env: Env) -> YieldInfo {
        YieldInfo {
            deployed_principal: env
                .storage()
                .persistent()
                .get(&DataKey::DeployedPrincipal)
                .unwrap_or(0),
            harvested_yield: env
                .storage()
                .persistent()
                .get(&DataKey::HarvestedYield)
                .unwrap_or(0),
            strategy: env.storage().persistent().get(&DataKey::YieldStrategy),
            reserve_ratio: env
                .storage()
                .persistent()
                .get(&DataKey::ReserveRatio)
                .unwrap_or(0),
            max_deploy_ratio: env
                .storage()
                .persistent()
                .get(&DataKey::MaxDeployRatio)
                .unwrap_or(10_000),
        }
    }

    // ── Existing admin functions ───────────────────────────────────────────

    pub fn pause(env: Env) -> Result<(), Error> {
        let merchant: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        merchant.require_auth();

        env.storage().instance().set(&DataKey::IsPaused, &true);

        PauseEvent {
            ledger: env.ledger().sequence(),
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    pub fn unpause(env: Env) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        env.storage().instance().set(&DataKey::IsPaused, &false);

        UnpauseEvent {
            ledger: env.ledger().sequence(),
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Configure the dust sweep (issue #427): residual balances strictly
    /// below `threshold` are sweepable, and swept dust is sent to
    /// `treasury`. Merchant (admin) only.
    ///
    /// # Errors
    /// - `InvalidAmount`: `threshold <= 0`.
    /// - `SelfTransfer`: `treasury` is the vault itself.
    pub fn set_dust_config(env: Env, threshold: i128, treasury: Address) -> Result<(), Error> {
        dust::set_dust_config(&env, threshold, treasury)
    }

    /// Current dust threshold (defaults to [`dust::DEFAULT_DUST_THRESHOLD`]).
    pub fn get_dust_threshold(env: Env) -> i128 {
        dust::dust_threshold(&env)
    }

    /// Address that receives swept dust.
    pub fn get_dust_treasury(env: Env) -> Address {
        dust::dust_treasury(&env)
    }

    /// Sweep the unrefunded remainder of `payment_ref`'s escrow to the dust
    /// treasury and delete its refund record (issue #427). Merchant (admin)
    /// only. Returns the amount swept (`0` when the record was fully
    /// refunded and is only reclaimed).
    ///
    /// # Errors
    /// - `RefundNotFound`: no refund record exists for `payment_ref`.
    /// - `InvalidAmount`: the remainder is not strictly below the dust
    ///   threshold.
    /// - `TimelockNotExpired`: the escrow has not been closed for more than
    ///   [`dust::DUST_SWEEP_DELAY_LEDGERS`] ledgers.
    /// - `InsufficientFloat`: the vault cannot cover the remainder.
    pub fn sweep_dust(env: Env, payment_ref: BytesN<32>) -> Result<i128, Error> {
        dust::sweep_dust(&env, payment_ref)
    }

    /// Flash-borrow `amount` of the vault's liquid float (issue #442). The
    /// tokens are sent to `receiver`, whose `on_flash_loan` callback must
    /// return `amount` plus a 0.09% premium to the vault before this call
    /// ends; the premium is forwarded to the fee recipient. Merchant (admin)
    /// only. Returns the premium charged.
    ///
    /// # Errors
    /// - `InvalidAmount`: `amount <= 0`.
    /// - `SelfTransfer`: `receiver` is the vault itself.
    /// - `InsufficientFloat`: `amount` exceeds the liquid float, or the
    ///   receiver did not repay `amount + fee` (the loan is reverted).
    pub fn flash_loan(
        env: Env,
        receiver: Address,
        amount: i128,
        data: Bytes,
    ) -> Result<i128, Error> {
        flash_loan::flash_loan(&env, receiver, amount, data)
    }

    /// Tops up the TTL of the v2 refund record for `payment_ref`: the entry is
    /// extended by the ledgers still remaining before `paid_at_ledger +
    /// refund_window` (the window read from instance storage), with a floor of
    /// `TTL_EXTEND`, or by the network maximum TTL when the window is 0 — the
    /// same "no time bound" reading `refund` gives it. Takes no auth, requires
    /// no admin, and changes nothing but the extension, so any caller may keep
    /// a record alive. Returns `Error::RefundNotFound` when the vault holds no
    /// v2 record for that reference.
    pub fn extend_refund_ttl(env: Env, payment_ref: BytesN<32>) -> Result<(), Error> {
        let record: RefundRecord = env
            .storage()
            .persistent()
            .get(&DataKey::RefundV2(payment_ref.clone()))
            .ok_or(Error::RefundNotFound)?;

        let window: u32 = env
            .storage()
            .instance()
            .get(&DataKey::RefundWindow)
            .ok_or(Error::NotInitialized)?;

        let extend_to = refund_record_ttl_extend_to(&env, window, record.paid_at_ledger);
        // Threshold == extend_to: a caller invoking this well before expiry
        // (which is the whole point of a manual top-up) must still see it
        // take effect. TTL_THRESHOLD (100 ledgers, ~8 minutes) would make
        // this silently succeed as a no-op unless called in that final
        // sliver before the entry actually expires.
        env.storage().persistent().extend_ttl(
            &DataKey::RefundV2(payment_ref),
            extend_to,
            extend_to,
        );
        Ok(())
    }

    /// Begins the two-step admin handover: stores `new_admin` under
    /// `PendingAdmin` and publishes `AdminTransferInitiatedEvent`.
    /// Pre-condition: the vault has an `Admin`, else `Error::NotInitialized`,
    /// and that admin must authorize. Nothing changes until `accept_admin`
    /// runs with the pending admin's own auth.
    pub fn transfer_admin(env: Env, new_admin: Address) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();

        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &new_admin);

        AdminTransferInitiatedEvent {
            from: admin.clone(),
            to: new_admin,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    pub fn accept_admin(env: Env) -> Result<(), Error> {
        let pending: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .ok_or(Error::NoPendingTransfer)?;
        pending.require_auth();

        let old_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;

        env.storage().instance().set(&DataKey::Admin, &pending);
        env.storage().instance().remove(&DataKey::PendingAdmin);

        AdminTransferAcceptedEvent {
            from: old_admin.clone(),
            to: pending,
        }
        .publish(&env);

        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    pub fn cancel_admin_transfer(env: Env) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();

        if !env.storage().instance().has(&DataKey::PendingAdmin) {
            return Err(Error::NoPendingTransfer);
        }
        env.storage().instance().remove(&DataKey::PendingAdmin);
        Ok(())
    }
}

/// Boundary test for `claim_single`'s checked cumulative sum (issue #718).
#[cfg(test)]
mod claim_single_overflow_tests;
/// Boundary tests for `deploy_to_yield`'s checked arithmetic (issue #719).
#[cfg(test)]
mod deploy_to_yield_overflow_tests;
/// Typed failure for the missing `DataKey::Token` in `deploy_to_yield` (issue #685).
#[cfg(test)]
mod deploy_to_yield_token_tests;
#[cfg(test)]
mod dust_tests;
/// Typed failure for the missing `DataKey::RefundWindow` in `extend_refund_ttl`
/// (issue #686).
#[cfg(test)]
mod extend_refund_ttl_window_tests;
#[cfg(test)]
mod flash_loan_tests;
#[cfg(test)]
mod fuzz_test;
/// Boundary test for `harvest_yield`'s checked running total (issue #720).
#[cfg(test)]
mod harvest_yield_overflow_tests;
#[cfg(test)]
mod migration_tests;
#[cfg(test)]
mod oracle_tests;
#[cfg(test)]
mod preview_settlement_overflow_tests;
#[cfg(test)]
mod recall_principal_overflow_tests;
#[cfg(test)]
mod reentrancy_tests;
/// Boundary test for `refund_fee`'s checked fee decomposition (issue #717).
#[cfg(test)]
mod refund_fee_overflow_tests;
#[cfg(test)]
mod settlement_ceiling_test;
#[cfg(test)]
mod settlement_test;
/// Yield-bearing escrow strategy hook tests (issue #415).
#[cfg(test)]
mod strategy_tests;
#[cfg(test)]
mod test;
#[cfg(test)]
mod test_helpers;
#[cfg(test)]
mod tier_tests;
#[cfg(test)]
mod token_agnostic_tests;
#[cfg(test)]
mod yield_tests;

/// Security audit tests for the commit-reveal scheme (issue #128): simulate
/// and block front-running attempts against commit/reveal.
#[cfg(test)]
mod commit_reveal_tests;

// Tier A soroban-budget-assert gates. Compiled only when the `budget-assert`
// feature is enabled (the budget CI job), so the normal test/clippy runs stay
// free of the prebuilt-WASM requirement and the `budget_macros` dev-dependency.
#[cfg(all(test, feature = "budget-assert"))]
mod budget_test;

#[cfg(test)]
mod pre_init_errors {
    use super::*;
    use crate::test_helpers::vault_init;
    use soroban_sdk::{testutils::Address as _, Address, BytesN, Env, Vec};

    fn uninitialized_vault(env: &Env) -> Address {
        let vault_id = env.register(
            RefundVault,
            (vault_init(
                env,
                &Address::generate(env),
                &Address::generate(env),
                0,
            ),),
        );
        env.as_contract(&vault_id, || {
            env.storage().instance().remove(&DataKey::Admin);
            env.storage().instance().remove(&DataKey::Token);
            env.storage().instance().remove(&DataKey::DomainSeparator);
            env.storage().instance().remove(&DataKey::RefundWindow);
        });
        vault_id
    }

    #[test]
    fn test_uninitialized_refund_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let vault_id = uninitialized_vault(&env);
        let vault = RefundVaultClient::new(&env, &vault_id);

        let payment_ref = BytesN::from_array(&env, &[1u8; 32]);
        let recipient = Address::generate(&env);
        let res = vault.try_refund(&payment_ref, &recipient, &100, &10, &100, &None, &0);
        assert_eq!(res, Err(Ok(Error::NotInitialized)));
    }

    #[test]
    fn test_uninitialized_claim_batch_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let vault_id = uninitialized_vault(&env);
        let vault = RefundVaultClient::new(&env, &vault_id);

        let mut claims = Vec::new(&env);
        claims.push_back(RefundClaim {
            payment_ref: BytesN::from_array(&env, &[1u8; 32]),
            recipient: Address::generate(&env),
            amount: 100,
            paid_at_ledger: 10,
            payment_amount: 100,
            vdf_proof: None,
        });
        let res = vault.try_claim_batch(&claims, &0);
        assert_eq!(res, Err(Ok(Error::NotInitialized)));
    }

    #[test]
    fn test_uninitialized_process_batch_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let vault_id = uninitialized_vault(&env);
        let vault = RefundVaultClient::new(&env, &vault_id);

        let mut refunds = Vec::new(&env);
        refunds.push_back(RefundParam {
            payment_ref: BytesN::from_array(&env, &[1u8; 32]),
            recipient: Address::generate(&env),
            amount: 100,
            paid_at_ledger: 10,
            payment_amount: 100,
            vdf_proof: None,
        });
        let res = vault.try_process_batch(&refunds, &0);
        assert_eq!(res, Err(Ok(Error::NotInitialized)));
    }

    #[test]
    fn test_uninitialized_get_domain_separator_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let vault_id = uninitialized_vault(&env);
        let vault = RefundVaultClient::new(&env, &vault_id);

        let res = vault.try_get_domain_separator();
        assert_eq!(res, Err(Ok(Error::NotInitialized)));
    }

    #[test]
    fn test_uninitialized_set_token_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let vault_id = uninitialized_vault(&env);
        let vault = RefundVaultClient::new(&env, &vault_id);

        let token = Address::generate(&env);
        let res = vault.try_set_token(&token);
        assert_eq!(res, Err(Ok(Error::NotInitialized)));
    }

    #[test]
    fn test_uninitialized_deploy_to_yield_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let vault_id = uninitialized_vault(&env);
        let vault = RefundVaultClient::new(&env, &vault_id);

        let res = vault.try_deploy_to_yield(&100);
        assert_eq!(res, Err(Ok(Error::NotInitialized)));
    }

    #[test]
    fn test_uninitialized_extend_refund_ttl_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let vault_id = uninitialized_vault(&env);
        let vault = RefundVaultClient::new(&env, &vault_id);

        let payment_ref = BytesN::from_array(&env, &[1u8; 32]);
        let buyer = Address::generate(&env);

        env.as_contract(&vault_id, || {
            let ledger = env.ledger().sequence();
            env.storage().persistent().set(
                &DataKey::RefundV2(payment_ref.clone()),
                &RefundRecord {
                    amount_refunded: 100,
                    payment_amount: 100,
                    paid_at_ledger: ledger,
                    recipient: buyer,
                    ledger,
                },
            );
        });

        let res = vault.try_extend_refund_ttl(&payment_ref);
        assert_eq!(res, Err(Ok(Error::NotInitialized)));
    }
}
