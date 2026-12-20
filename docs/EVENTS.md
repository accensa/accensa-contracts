# Accensa Contracts Event Reference

This document describes the events emitted by the `accensa-contracts`. These events form a **public interface** for indexers.

## Stability Policy
As documented in [`CONTRIBUTING.md`](../CONTRIBUTING.md), event topics and field names are guaranteed to be stable. Any modification to an event's shape or topic tuple is considered a breaking change.

When consuming these events, indexers should:
- Filter by the exact topic tuple documented below.
- Tolerate any unknown additional fields that may be appended in future non-breaking updates.

### Making a breaking change

The guarantee above holds within a minor version line. A change that would break
an indexer (a topic tuple, or removing, renaming or retyping a data field) is
allowed only if the pull request that makes it does all of the following:

1. **Announce it.** Add a `Breaking` entry under `[Unreleased]` in
   [`CHANGELOG.md`](../CHANGELOG.md), and a note on this page giving the old and
   the new shape of every affected event.
2. **Version it.** Name the release that carries it, following
   [`RELEASING.md`](./RELEASING.md): a new **minor** version while below
   `1.0.0`, a new **major** version after.
3. **Support the migration.** A deployed contract keeps emitting the shape it
   was built with until it is upgraded or replaced. The release notes must list
   both shapes so indexers can decode each contract by the version it runs, and
   the old shape stays documented here for at least one further minor release.

A change that skips any of these is a defect, not an exception.

---

## `ReceiptAnchor` Events

`ReceiptAnchor` partitions receipts into logical shards. Every batch-scoped
event therefore carries a leading `shard_id` topic: each `shard_id` owns an
independent batch stream, so `batch_id` alone does not identify a batch.

> **Breaking change, to ship in `0.4.0`:** `AnchorEvent` and `PruneEvent` gained a
> leading `shard_id` topic. An indexer filtering on the previous two-element
> tuples matches nothing. Filter on `("anchor_event", shard_id, batch_id)` and
> read `shard_id` from the topics, not the data map.
>
> | Event | Up to `0.3.0` | From `0.4.0` |
> |---|---|---|
> | `AnchorEvent` | `("anchor_event", batch_id)` | `("anchor_event", shard_id, batch_id)` |
> | `PruneEvent` | `("prune_event", start_batch_id)` | `("prune_event", shard_id, start_batch_id)` |
>
> This change predates the process above and was recorded here without a version
> or a changelog entry; both are now added. Builds from `main` made since the
> change still report version `0.3.0`, so for those the version does not tell
> the two shapes apart.

### 1. `AnchorEvent`
Emitted when a new batch of receipts is anchored by the merchant.

- **Topics**: `("anchor_event", shard_id: u64, batch_id: u64)`
- **Data Map**:
  - `root` (`BytesN<32>`): The Merkle root of the batch.
  - `count` (`u32`): Number of receipts in the batch.
  - `period_start` (`u64`): Start time of the batch period.
  - `period_end` (`u64`): End time of the batch period.
  - `anchored_ledger` (`u32`): The ledger sequence when the batch was anchored.

*Note: The data map is structurally identical to the `BatchRecord` returned by `get_batch(shard_id, batch_id)`.*

### 2. `PruneEvent`
Emitted when old batches are pruned from a shard's stream to reclaim rent. Not
emitted when a call deletes nothing (the cursor did not advance).

- **Topics**: `("prune_event", shard_id: u64, start_batch_id: u64)`
- **Data Map**:
  - `end_batch_id` (`u64`): The upper bound (inclusive) of the pruned range.

The deleted batch ids are exactly `[start_batch_id, end_batch_id]` — inclusive
on both ends — so a reader can drop the whole closed range from its index.

### 3. `ShardCreatedEvent`
Emitted when the router factory-deploys a new storage shard to hold a fresh
capacity range within a logical shard's batch stream. One is emitted per
`SHARD_CAPACITY` (200) batches per `shard_id`, on the anchor that first lands in
the new range.

- **Topics**: `("shard_created_event", shard_id: u64, shard_index: u64)`
- **Data Map**:
  - `shard_address` (`Address`): The deployed `ReceiptShard` contract.
  - `start_batch_id` (`u64`): First batch id this storage shard holds (inclusive).
  - `end_batch_id` (`u64`): Upper bound of the range (exclusive).

*Note: `shard_index` is the capacity index within `shard_id`'s stream, not a
logical shard id. `(shard_id, shard_index)` together identify a storage shard.*

### 4. `InitializedEvent`
Emitted once by `initialize(merchant, shard_wasm_hash)`, after the admin, shard
wasm hash and default configuration have been written.

- **Topics**: `("initialized_event", merchant: Address)`
- **Data Map**:
  - `shard_wasm_hash` (`BytesN<32>`): The `ReceiptShard` wasm the anchor deploys storage shards from.
  - `ledger` (`u32`): The ledger sequence of the initialization.

### 5. `RateLimitUpdatedEvent`
Emitted when the merchant reconfigures the `anchor_batch` token-bucket rate
limit via `set_anchor_rate_limit(burst_capacity, refill_interval_secs)`.

- **Topics**: `("rate_limit_updated_event", previous_burst_capacity: u32, previous_refill_interval_secs: u32)`
- **Data Map**:
  - `new_burst_capacity` (`u32`): The burst capacity in force after the change.
  - `new_refill_interval_secs` (`u32`): The refill interval in force after the change.
  - `ledger` (`u32`): The ledger sequence of the change.

The topics carry the configuration in force *before* the change and the data
map the one in force *after* it, so a reader reconstructing the limiter never
needs to join two events. A `{0, 0}` pair (on either side) means rate limiting
is disabled.

### 6. `AnchorIntervalUpdatedEvent`
Emitted when the merchant reconfigures the minimum interval (in seconds)
between consecutive anchors via `set_min_anchor_interval(interval)`.

- **Topics**: `("anchor_interval_updated_event", previous_interval: u32)`
- **Data Map**:
  - `new_interval` (`u32`): The interval in force after the change; `0` disables the check.
  - `ledger` (`u32`): The ledger sequence of the change.

### 7. `BountyAssetUpdatedEvent`
Emitted when the merchant reconfigures the token asset every newly deployed
storage shard uses to pay pruning bounties via `set_bounty_asset(asset)`
(issue #998). Shards already deployed keep the asset they were constructed
with; the change applies only to shards created afterwards.

- **Topics**: `("bounty_asset_updated_event", previous_asset: Option<Address>)`
- **Data Map**:
  - `new_asset` (`Address`): The bounty asset in force after the change.
  - `ledger` (`u32`): The ledger sequence of the change.

`previous_asset` is `None` on the first configuration and the replaced asset on
every later call.

---

### `ReceiptLeafInsertedEvent`
Emitted when `insert_receipt_leaf` appends a receipt to the continuous-anchoring
incremental Merkle tree (issue #424).

- **Topics**: `("receipt_leaf_inserted_event", leaf_index: u64)`
- **Data Map**:
  - `leaf` (`BytesN<32>`): The appended leaf hash.
  - `root` (`BytesN<32>`): The tree root after the insertion (same sorted-pair, duplicate-odd-node convention as batch roots).

## `ReceiptShard` Events

### `ShardsConsolidated`
Emitted when batch records are migrated from a source storage shard into a destination shard.

- **Topics**: `("shards_consolidated", source_shard_id: u64, destination_shard_id: u64)`
- **Data Map**:
  - `migrated_count` (`u32`): Number of batch records moved by the operation.

The source deletes each record only after the destination returns the identical
record, preserving the complete `BatchRecord` including its Merkle root.

## `RefundVault` Events

### 8. `DepositEvent`
Emitted when the merchant tops up the vault's float.

- **Topics**: `("deposit_event", from: Address)`
- **Data Map**:
  - `amount` (`i128`): The amount deposited (in the token's smallest unit).

### 9. `RefundEvent`
Emitted when a payment is refunded to an agent. A `claim_batch` or
`process_batch` call emits one `RefundEvent` per applied claim, in claim order
(the same event as a single `refund`). A claim that fails emits no event — in
`claim_batch` the whole call reverts; in `process_batch` the claim is simply
not applied and reported as `false` in the returned `Vec<bool>`.

- **Topics**: `("refund_event", payment_ref: BytesN<32>)`
- **Data Map**:
  - `amount` (`i128`): The amount refunded in this call, before the fee is deducted (in the token's smallest unit).
  - `fee` (`i128`): The fee deducted from `amount` and paid to the fee recipient in this call. `0` when no fee is configured.
  - `cumulative_refunded` (`i128`): The running total across all refunds for this `payment_ref` (pre-fee), so an indexer knows the state without summing history.
  - `recipient` (`Address`): The address that received the payout.
  - `ledger` (`u32`): The ledger sequence of the refund.
- **Fee accounting:** The payout paid to `recipient` equals `amount - fee`; the total outflow per claim equals `amount`, so fees never expand the `payment_amount` ceiling or the float check. When a fee is charged and no recipient is configured, the fee defaults to the merchant.

*Note: `fee` and `cumulative_refunded` are appended fields; per the stability policy, indexers must tolerate them rather than expect the historical `(amount, recipient, ledger)` shape.*

### 10. `BatchRefundEvent`
Emitted once per `process_batch` call instead of one `RefundEvent` per item.
Keeping the batch to a single compact event is what lets 50+ refunds fit inside
a transaction's 16 KiB contract-event budget (a per-refund event would cap
batches at ~30).

- **Topics**: `("batch_refund_event",)`
- **Data Map**:
  - `payment_refs` (`Vec<BytesN<32>>`): The payment refs, in submission order.
  - `results` (`Vec<bool>`): Per-item outcome, aligned 1:1 with `payment_refs`
    (`true` = refund executed; `false` = item failed validation and was skipped).

*Per-item outcomes are not persisted in the event; call `get_refund(payment_ref)`
to inspect a refund record.*

### 11. `WithdrawEvent`
Emitted when the merchant withdraws funds from the float.

- **Topics**: `("withdraw_event", to: Address)`
- **Data Map**:
  - `amount` (`i128`): The amount withdrawn (in the token's smallest unit).

### 12. `PauseEvent`
Emitted when the merchant pauses the vault, halting deposits, refunds and withdrawals.

- **Topics**: `("pause_event", ledger: u32)`
- **Data Map**: *(empty)*

### 13. `UnpauseEvent`
Emitted when the merchant unpauses the vault.

- **Topics**: `("unpause_event", ledger: u32)`
- **Data Map**: *(empty)*

The `ledger` topic lets an indexer reconstruct pause windows from the event log alone: a vault is paused between a `pause_event` and the next `unpause_event`.

### 14. `RefundWindowUpdatedEvent`
Emitted when the merchant changes the refund window.

- **Topics**: `("refund_window_updated_event", previous_window: u32, new_window: u32)`
- **Data Map**: *(empty)*

Both values are carried so a reader can tell whether a refund rejected at a given ledger was rejected under the old rule or the new one.

### 15. `OraclePolicySetEvent`
Emitted when the merchant installs (or replaces) the dynamic oracle policy
that gates refunds.

- **Topics**: `("oracle_policy_set_event", feed_id: BytesN<32>)`
- **Data Map**:
  - `threshold` (`i128`): The median value (in the feed's scale) at which the condition flips.
  - `refund_when_below` (`bool`): `true` = refunds allowed while the median is strictly below the threshold; `false` = allowed while strictly above.
  - `max_staleness_ledgers` (`u32`): Maximum allowed age of a feed value; `0` = never stale.

The data map carries the full condition, so an indexer can reconstruct the
policy in force from the event log alone.

### 16. `OraclePolicyClearedEvent`
Emitted when the merchant removes the dynamic oracle policy, restoring purely
time-window-based refunds.

- **Topics**: `("oracle_policy_cleared_event", feed_id: BytesN<32>)`
- **Data Map**: *(empty)*

The `feed_id` is the feed of the policy that was in force, captured before it
was removed, so a reader can correlate the clear with the preceding set event.

### 17. `DustSweptEvent`
Emitted when `sweep_dust` recovers the unrefunded remainder of a closed escrow
(strictly below the dust threshold, closed for more than ~90 days) and deletes
its refund record.

- **Topics**: `("dust_swept_event", payment_ref: BytesN<32>)`
- **Data Map**:
  - `amount` (`i128`): The residual transferred to the treasury. `0` when the payment was fully refunded and the record was only reclaimed.
  - `treasury` (`Address`): The address that received the dust.

## `Governance` Events

### `AnonymousVoteCast` (issue #441)
Emitted only after a valid LSAG anonymous vote is accepted. Unlike the
address-based `VoteCast`, the event contains no voter address or key image.

- **Topics**: `("anonymous_vote_cast", proposal_id: u64)`
- **Data Map**:
  - `support` (`bool`): Whether the vote supports the proposal.
  - `weight` (`u64`): The quadratic weight applied to the proposal tally.

An anonymous ring must contain registered voting keys whose members have the
same quadratic weight. This lets the contract update the existing aggregate
tally without learning which ring member signed. The signed message is
available from `get_anonymous_vote_message(proposal_id, support, ring)`.

## `StateChannel` Events

### `ChannelClosedCooperative`
Emitted when `mutual_close` settles a channel from a final balance split
signed by both the sender and the receiver (issue #412). The challenge window
is skipped and the channel's storage entries are deleted.

- **Topics**: `("channel_closed_cooperative", channel_id: u64)`
- **Data Map**:
  - `receiver_balance` (`i128`): Amount paid to the receiver.
  - `sender_balance` (`i128`): Amount returned to the sender.

## `TimePolicy` Events

### `OracleResolutionApplied`
Emitted when a delivery oracle's fresh report decides a refund claim
(issue #426): `Lost` admits the refund, `Delivered` rejects it. A `Delivered`
rejection fails the invocation, so in practice indexers only observe this
event for admitted claims.

- **Topics**: `("oracle_resolution_applied", payment_ref: BytesN<32>)`
- **Data Map**:
  - `oracle` (`Address`): The oracle contract that was consulted.
  - `status` (`DeliveryStatus`): `Lost` or `Delivered`.
  - `reported_at` (`u64`): Timestamp of the oracle's observation.
  - `proof` (`BytesN<32>`): The oracle's opaque evidence.

## `MultisigAccount` Events

### `DailyLimitSet`
Emitted when governance sets or clears a token's daily allowance for
sub-threshold signers (issue #413).

- **Topics**: `("daily_limit_set", token: Address)`
- **Data Map**:
  - `limit` (`i128`): The new daily allowance. `0` means sub-threshold spending of this token is disabled.

### `PausedEvent`
Emitted when the account's emergency pause is engaged, by the account itself
(`threshold` signers) or by its security guardian. While paused the account
refuses to authorize any call except its own `pause`, `unpause`,
`set_guardian` and `rotate_signers_and_threshold`.

- **Topics**: `("paused_event", ledger: u32)`
- **Data Map**:
  - `by` (`Address`): The account's own address (threshold signers) or the guardian.

### `UnpausedEvent`
Emitted when the account's emergency pause is lifted.

- **Topics**: `("unpaused_event", ledger: u32)`
- **Data Map**:
  - `by` (`Address`): The account's own address (threshold signers) or the guardian.

The account is paused between a `paused_event` and the next `unpaused_event`.

### `GuardianSetEvent`
Emitted when the account's threshold signers set, replace or clear the security
guardian.

- **Topics**: `("guardian_set_event",)`
- **Data Map**:
  - `previous` (`Option<Address>`): The guardian before the change.
  - `new` (`Option<Address>`): The guardian after the change; `None` = no guardian.

### `QueuePrunedEvent`
Emitted when `timelock::prune_expired_queue` removes an abandoned queued
transaction whose execution window elapsed without enough approvals.

- **Topics**: `("queue_pruned_event", queue_id: u64)`
- **Data Map**:
  - `caller` (`Address`): The registered signer or per-transaction guardian that pruned the entry.

---

## `StreamVault` Events

### `StreamCreatedEvent`
Emitted when a new payment stream is created via `create_stream`.

- **Topics**: `("stream_created_event", stream_id: u64)`
- **Data Map**:
  - `buyer` (`Address`): Stream buyer whose auth was required and whose deposit was escrowed.
  - `start_ledger` (`u32`): Ledger sequence at which accrual begins.
  - `stop_ledger` (`u32`): Ledger sequence at which the deposit is fully streamed.
  - `rate_per_ledger` (`i128`): Token amount streamed per ledger.
  - `deposit` (`i128`): Total escrowed deposit.

### `StreamClaimedEvent`
Emitted when streamed funds are claimed via `claim_stream`. If a fully claimed
stream is closed at or after its stop ledger, this is emitted with `amount: 0`
and `closed: true` and the stream record is removed.

- **Topics**: `("stream_claimed_event", stream_id: u64)`
- **Data Map**:
  - `amount` (`i128`): Amount paid out in this claim.
  - `total_claimed` (`i128`): Cumulative amount claimed on this stream.
  - `closed` (`bool`): Whether the stream reached full payout and closed.

### `StreamPausedEvent`
Emitted when the buyer pauses a stream.

- **Topics**: `("stream_paused_event", stream_id: u64)`
- **Data Map**:
  - `ledger` (`u32`): Ledger sequence when the stream was paused.

### `StreamResumedEvent`
Emitted when the buyer resumes a paused stream.

- **Topics**: `("stream_resumed_event", stream_id: u64)`
- **Data Map**:
  - `ledger` (`u32`): Ledger sequence when the stream was resumed.
  - `stop_ledger` (`u32`): Updated stop ledger shifted by the paused duration.

### `StreamCancelledEvent`
Emitted when the buyer cancels a stream.

- **Topics**: `("stream_cancelled_event", stream_id: u64)`
- **Data Map**:
  - `merchant_amount` (`i128`): Streamed-but-unclaimed amount paid to the merchant.
  - `buyer_amount` (`i128`): Unspent principal returned to the buyer.

---

## `Treasury` Events

### `ScheduleCreatedEvent`
Emitted when the admin creates a vesting schedule via `add_schedule` or `add_team_schedule`.

- **Topics**: `("schedule_created_event", beneficiary: Address)`
- **Data Map**:
  - `total` (`i128`): Total allocation in token smallest units.
  - `start` (`u64`): Unix start timestamp in seconds.
  - `cliff` (`u64`): Cliff delay in seconds.
  - `duration` (`u64`): Linear release window in seconds.

### `ClaimedEvent`
Emitted when a beneficiary claims vested tokens via `claim_vested`.

- **Topics**: `("claimed_event", beneficiary: Address)`
- **Data Map**:
  - `amount` (`i128`): Tokens paid out by this call.
  - `total_claimed` (`i128`): Cumulative tokens claimed by this beneficiary.

### `BuybackConfiguredEvent`
Emitted when governance updates buyback parameters via `set_buyback_config`.

- **Topics**: `("buyback_configured_event", fee_token: Address, governance_token: Address)`
- **Data Map**:
  - `router` (`Address`): AMM router contract address.
  - `burn_address` (`Address`): Destination address for bought-back governance tokens.

### `BuybackExecutedEvent`
Emitted when a buyback swap completes via `execute_buyback`.

- **Topics**: `("buyback_executed_event", governance_token: Address)`
- **Data Map**:
  - `amount_in` (`i128`): Fee tokens spent.
  - `amount_out` (`i128`): Governance tokens bought and burned.
  - `burn_address` (`Address`): Burn destination address.

### `FeesLiquidatedEvent`
Emitted when accrued fee tokens are swapped to the stablecoin via `liquidate_fees`.

- **Topics**: `("fees_liquidated_event", token_in: Address)`
- **Data Map**:
  - `token_out` (`Address`): Stablecoin received.
  - `amount_in` (`i128`): Input token amount swapped.
  - `amount_out` (`i128`): Stablecoin amount received.
  - `min_out` (`i128`): Oracle-derived slippage floor.

### `StrategyWhitelistedEvent`
Emitted when a strategy is whitelisted or revoked.

- **Topics**: `("strategy_whitelisted_event", strategy: Address)`
- **Data Map**:
  - `whitelisted` (`bool`): `true` when added, `false` when revoked.

### `AllocationsUpdatedEvent`
Emitted when governance updates strategy target weights via `set_allocations`.

- **Topics**: `("allocations_updated_event",)`
- **Data Map**:
  - `allocations` (`Vec<StrategyAllocation>`): Stored strategy allocations.

### `PortfolioRebalancedEvent`
Emitted when `rebalance_portfolio` completes.

- **Topics**: `("portfolio_rebalanced_event",)`
- **Data Map**:
  - `total_deployed` (`i128`): Total principal deployed across strategies.
  - `allocations` (`Vec<StrategyAllocation>`): Resulting strategy positions.

### `StrategyRecalledEvent`
Emitted when principal and yield are recalled from a strategy.

- **Topics**: `("strategy_recalled_event", strategy: Address)`
- **Data Map**:
  - `principal` (`i128`): Principal returned.
  - `yield_amount` (`i128`): Accrued yield returned.

### `RevenueSweptEvent`
Emitted when an automated revenue sweep runs.

- **Topics**: `("revenue_swept_event", timestamp: u64)`
- **Data Map**:
  - `swept_amount` (`i128`): Principal swept into strategies.
  - `new_last_sweep` (`u64`): Updated last-sweep timestamp.

### `YieldDistributedEvent`
Emitted when yield is distributed via `distribute_yield`.

- **Topics**: `("yield_distributed_event", token: Address)`
- **Data Map**:
  - `amount` (`i128`): Yield amount distributed.
  - `accumulator` (`i128`): Updated global yield accumulator.
  - `total_staked` (`i128`): Total staked tokens at distribution time.

### `YieldClaimedEvent`
Emitted when a staker claims yield via `claim_yield`.

- **Topics**: `("yield_claimed_event", user: Address)`
- **Data Map**:
  - `amount` (`i128`): Yield claimed in this call.
  - `total_claimed` (`i128`): Cumulative yield claimed by `user`.

### `StakedEvent` / `UnstakedEvent`
Emitted when a user stakes or unstakes tokens.

- **Topics**: `("staked_event", user: Address)` / `("unstaked_event", user: Address)`
- **Data Map**:
  - `amount` (`i128`): Amount staked or unstaked.
  - `total_staked` (`i128`): Global total staked after the call.

---

## `InsurancePool` Events

### `DepositEvent` / `WithdrawEvent`
Emitted when a user supplies or withdraws capital.

- **Topics**: `("deposit_event", user: Address)` / `("withdraw_event", user: Address)`
- **Data Map**:
  - `amount` (`i128`): Amount deposited or withdrawn.
  - `total_supplied` (`i128`): Global total supplied after the call.

### `BorrowEvent` / `RepayEvent`
Emitted when a user borrows against collateral or repays debt.

- **Topics**: `("borrow_event", user: Address)` / `("repay_event", user: Address)`
- **Data Map**:
  - `amount` (`i128`): Amount borrowed or repaid.
  - `total_borrowed` (`i128`): Global total borrowed after the call.

---

## `Privacy` Events

### `EscrowCreatedEvent`
Emitted when a concealed escrow is created.

- **Topics**: `("escrow_created_event", escrow_id: u64)`
- **Data Map**:
  - `commitment` (`BytesN<32>`): Commitment to the concealed amount.
  - `min_amount` (`i128`): Minimum proven amount required.

### `EscrowVerifiedEvent` / `EscrowRejectedEvent`
Emitted when a Groth16 proof for an escrow is accepted or rejected.

- **Topics**: `("escrow_verified_event", escrow_id: u64)` / `("escrow_rejected_event", escrow_id: u64)`
- **Data Map**: empty.

---

## `Reputation` Events

### `BadgeMintedEvent`
Emitted when a juror badge is first minted.

- **Topics**: `("badge_minted_event", token_id: u64, owner: Address)`
- **Data Map**:
  - `tier` (`BadgeTier`): Initial badge tier.

### `BadgeUpgradedEvent`
Emitted when a juror badge's tier is upgraded in place.

- **Topics**: `("badge_upgraded_event", token_id: u64, owner: Address)`
- **Data Map**:
  - `from_tier` (`BadgeTier`): Tier before the upgrade.
  - `to_tier` (`BadgeTier`): Tier after the upgrade.

### `ResolutionRecordedEvent`
Emitted on every accepted dispute resolution recorded for a juror.

- **Topics**: `("resolution_recorded_event", dispute_id: u64, owner: Address)`
- **Data Map**:
  - `accurate_resolutions` (`u64`): Updated accurate resolution count.
  - `ledger` (`u32`): Ledger sequence of the record.

### `CreditUpdatedEvent`
Emitted when a buyer's credit score changes.

- **Topics**: `("credit_updated_event", buyer: Address)`
- **Data Map**:
  - `old_score` (`u64`): Score before the update.
  - `new_score` (`u64`): Score after the update.
  - `reason` (`ScoreChangeReason`): Reason for the change.

### `SbtIssuedEvent` / `SbtRevokedEvent` / `SbtSlashedEvent`
Emitted when a soulbound credential is issued, revoked, or slashed.

- **Topics**: `("sbt_issued_event", token_id: u64, owner: Address)` / `("sbt_revoked_event", token_id: u64, owner: Address)` / `("sbt_slashed_event", token_id: u64, owner: Address)`
- **Data Map**:
  - `SbtIssuedEvent`: `class` (`CredentialClass`)
  - `SbtRevokedEvent`: empty
  - `SbtSlashedEvent`: `slashed_at` (`u32`), `reason` (`String`)

---

## `RefundVaultFactory` Events

### `VaultDeployedEvent`
Emitted when the factory deploys a new `RefundVault` instance for a merchant.

- **Topics**: `("vault_deployed_event", merchant: Address)`
- **Data Map**:
  - `vault` (`Address`): Deployed `RefundVault` contract address.

---

## `Oracle` Events

`Oracle` (`contracts/oracle`) currently defines no `#[contractevent]` structs and emits no custom contract events.

---

## Additional Contract Events

Events for `Governance` (beyond `AnonymousVoteCast` above), `UptoAuthorization`
and `CrossChain` are catalogued in
[`EVENTS_GOVERNANCE.md`](EVENTS_GOVERNANCE.md). The same stability policy
applies.
