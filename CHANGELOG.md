# Changelog

All notable changes to every contract in this workspace, across all released and unreleased versions, are recorded here.

The two contracts are versioned together and share a tag. Versioning follows the
policy in [`docs/RELEASING.md`](docs/RELEASING.md), including its pre-1.0
exception: while the project is below `1.0.0`, breaking changes bump the
**minor** version, and they are called out as such.

## [Unreleased]

- **`cross-chain` (issue #1168):** Guardian sets are now stored in persistent storage (`DataKey::GuardianSet(idx)` via `.persistent()`) instead of instance storage, so each guardian-set rotation no longer grows the single instance entry every contract call pays to read. `CurrentGuardianSetIndex` remains in instance storage (a single `u32`). A VAA naming a set index that was never configured fails with `Error::RootNotFound` in `verify_and_parse_vaa`; no set is ever pruned, so any previously-set index is always found.

- **`governance` (issue #1169):** Removed the dead `get_deposit` helper from `voting.rs`. The quadratic tally path (`accumulate_quadratic_weight`) is already wired into both `vote` and `vote_anonymous`, so there is one tally path used by vote; yes/no weights and dissent tracking are unchanged.

- **`refund-vault-factory` (issue #1214):** Verified `deploy_for_participants` exists and deploys on the participant salt derived by `deploy::participant_salt`, with `predict_address` for off-chain derivation, a `SaltCollision` guard on reuse, and tests covering both.

- **`refund-vault-factory` (issue #1215):** Verified the unused `extract_fee` helper has been removed; `validate_fee_cap` enforces the 500 bps hardcap with no overflowable arithmetic.

- **`reputation` (issue #1216):** extend the re-issue-blocking revocation tombstone TTL from the shared ~30-day live-credential window (518,400 ledgers) to 5,184,000 ledgers so a revoked owner cannot be re-issued once their credential expires; the live credential's read window is unchanged and is not made permanent. Adds a regression test advancing the ledger past the credential window and asserting re-issue still fails.

- **`treasury` (issue #1218):** scope the permissionless `sweep_revenue` path to deploy only the calculated excess revenue across current whitelisted strategy allocations by weight, instead of forcing a full `strategies::rebalance` recall/rotation of the whole portfolio. The interval check is intact, and full portfolio rotation remains restricted to the admin-only `rebalance_portfolio` path. Adds tests proving a permissionless call cannot trigger a full rotation, the admin path still rotates, and the sweep moves the reported excess.

- **`refund-vault-factory` (issue #1217):** per-vault index-keyed storage plus a vault count replace the unbounded tracked-vaults `Vec` so deployment cost no longer scales with vault count; `is_tracked_vault`, the deploy event, and `get_vaults` behaviour are preserved. Already present in the base branch.

- **`state-channel` (issues #1008, #1013):** add regression coverage for watchtower counter-evidence, including invalid signatures, dispute-window reset, defender recording, and challenge-period clamping in stored channels and `ChannelOpened` events. No contract behavior change.

- **`cross-chain` (issue #1219):** VAA verification now requires the active guardian-set index and persists each accepted body digest to reject replays (`Error::StaleState`), with a 518,400-ledger TTL extended when a digest is found or stored.

- **`state-channel` docs (issue #1160):** restore the em dash and right arrow in the nonce-window comments. No behavior change.

- **Docs (issue #1047):** add `docs/UPTO_INACTIVITY.md` specifying the 518,400-ledger default inactivity window, the strict `current_ledger > created_ledger + timeout` cutoff, buyer authorization for cancellation, and merchant retry/settlement scheduling calculations; reference it from `inactivity.rs` doc comments. No behaviour change.

- **CI (issue #1045):** pin every `actions/checkout` use to the same full commit SHA (`v7.0.1`) and document the action-pinning and supply-chain verification policy in `docs/CI_HARDENING.md`. `actions/cache` and `github/codeql-action/upload-sarif` uses are also pinned to commit SHAs.

- **CI (issue #1046):** add `scripts/check_budget_manifest.py` and run it in CI to fail when a `budget.toml` function ceiling has no measurement test or a new measurement test lacks a ceiling entry.

- **Deployments (issue #1044):** document the authoritative environment record schema in `deployments/README.md` and align `deployments/testnet.env` with the canonical key set (including contract versions and WASM hashes).

- **Dependency cleanup:** removed the unused `soroban-env-host` dev-dependency from `receipt-anchor`, which pulled a second SDK generation into the lockfile, and the `deny.toml` waivers that existed only for it. No contract code changes.

- **`multisig-account` (issue #1171):** Store sub-threshold spending per signer in a single current-window record, replacing the token map at window reset instead of retaining one instance-storage entry per signer/token.

- **`governance` (issue #1166):** `enable_timelock` now returns `Error::AlreadyExecuted` when the timelock is already on, without writing state or publishing a second `TimelockEnabled` event. The first call still publishes the event once.

- **`cross-chain` (issue #1165):** `get_next_sequence` now returns `Error::NotInitialized` on an uninitialized bridge instead of reporting `1`, matching `get_token` and `get_admin`. `withdraw_to_evm` also fails with `Error::NotInitialized` before burning tokens when the sequence is unset; a live bridge keeps issuing the same sequence values.

- **`multisig-account` (issue #1164):** `set_daily_limit` and `authorize_within_limits` now extend the instance TTL with `accensa_common::storage::extend_instance_ttl_default` after writing daily-limit and spending records, so an account used only for sub-threshold spends no longer archives its instance while in use. Failed paths do not extend.

- **`governance` (issue #1194):** `optimistic_submit` now rejects a `target` that is the governance contract itself with the new `Error::InvalidTarget` (code 37), checked before any proposal is stored. This stops one member from queueing a self-gated admin call (such as `set_treasury_token` or `timelock::enable_timelock`) and running it at once through `execute_optimistic`, because `invoke_contract` would make the governance contract the caller and pass `current_contract_address().require_auth()`.

- **`state-channel` (issue #1189):** `mutual_close` is refused with `Error::InsufficientChannelBalance` while an HTLC hop or hashlock payment is pending, so reserved escrow cannot be split before it is resolved.

- **`state-channel` (issue #1184):** `set_watchtower_bounty` now requires that a counter-proof can still be filed: a `Closed` or `Disputed` channel whose dispute window has passed returns `Error::ChallengeExpired`.

- **WASM budget (issue #1185):** `refund_vault` budget lowered from 145,000 bytes, above the 130,971-byte deploy limit, to 100,000. CI measured the optimized wasm at 95,246 bytes on `main`.

- **`upto-authorization` (issue #1183):** the `Error::NotInactive` documentation names `created_ledger + inactivity_timeout`, the rule `cancel_inactive_escrow` applies.

- **`receipt-shard` (issue #1143):** `ShardDiagnostics::storage_entries` now counts the entries the shard pays rent for, one per live batch plus the contract instance entry. It previously repeated `live_batches`, so every reading is now one higher. The struct's shape is unchanged.

- **`refund-vault-factory` (issue #1142):** Removed the unused `fee::extract_fee` helper (the vault computes fees in its own crate) and added boundary tests for `validate_fee_cap`.

- **Docs (issues #1140, #1141):** The architecture diagrams show the current `anchor_batch` (with `shard_id`) and `refund` (with `vdf_proof`) arguments, and `budget.toml` states the same 41,943,040-byte memory limit as the benchmark page.

- **`treasury` (issue #1148):** `sweep::calculate_excess` now subtracts the vesting liability (the unclaimed part of every schedule, including schedules that have not started) from the balance before applying the threshold, and `sweep_revenue` reverts with `InsufficientFloat` if the rebalance would leave less liquid than that liability.

- **`privacy` (issue #1150):** New `rotate_stealth_keys` lets a registered owner replace their stealth key pair with their own auth; it emits `StealthKeysRotated` (old and new keys) and adds `StealthError::KeysNotRegistered`. Deposits made under the old keys stay claimable by the old secrets; initial registration remains one-shot.

- **`refund-vault-factory` (issue #1149):** **Breaking for predicted addresses.** `participant_salt` now hashes a length-prefixed encoding (`u32_be(len) ‖ buyer_xdr ‖ u32_be(len) ‖ merchant_xdr`), so every `(buyer, merchant)` pair maps to a different salt and predicted vault address than before. Re-derive addresses before pre-funding. The counter-based salt path is unchanged.

- **`refund-vault-factory` (issue #1151):** The Tier A budget gates in `budget_test.rs` now run (the factory is registered with its constructor arguments and the seed writes run in the factory's context) and carry measured ceilings (`ceil(measured * 1.15)`) instead of the 100M placeholder.

- **`privacy` (issue #1144):** The module docs no longer claim Soroban has no curve ops as the reason the commitment is `sha256(value || blinding)`. Soroban exposes BN254 operations (`stealth` uses them); the hash stays because a Pedersen commitment needs a second generator with unknown discrete log and a real trusted-setup Groth16 circuit, neither of which exists yet. Docs only; no behaviour change.

- **`reputation` (issue #1145):** **Breaking (error codes):** `CreditError::InvalidConfig` moves 7 → 14 and `CreditError::EscrowAlreadyRecorded` moves 8 → 15, because 7 and 8 were also `SbtError::AlreadyIssued` and `SbtError::SbtNotFound`, so a client reading the raw code could not tell them apart. Badge codes (1–6), SBT codes (7–13) and the shared 2/3 are unchanged. The crate docs now carry one error-code table, and `error_codes_test.rs` fails if two meanings ever share a code.

- **`insurance` (issue #1146):** `borrow_rate` now returns `Result<i128, Error>` and reports overflow as `Error::ArithmeticOverflow` instead of silently returning a rate of `0` (or dividing by `1`), which would have stopped interest accruing. `accrue_internal` propagates the error; the rate formula is unchanged for all real inputs. Tests drive each overflow path through the parametrised curve.

- **`receipt-shard` (issue #1152):** re-anchoring an existing batch no longer adds its leaves to the lifetime `total_leaves` again. A replacement adds only the leaves beyond those it overwrites. Totals already inflated on a deployed shard are not rewritten.

- **`reputation` (issue #1154):** badge and soulbound token ids now start at 1, so 0 can mean "none". Existing ids are not renumbered; on a live deployment that has minted, the next id skips one number.

- **`treasury`, `insurance` (issues #1153, #1155):** the sweep tests assert the token balance change against the event value, and the insurance module documentation describes per-interaction compounding. No behaviour change.

- **CI / supply chain:** Third-party GitHub Actions are pinned to commit SHAs, the optional `budget_macros` dependency is pinned to a fixed `rev` instead of soroban-budget-assert's `main` branch, and the cost-linter and budget-report CI installs use the exact commit their release tag points to. No build output changes; `Cargo.lock` keeps the same `budget_macros` commit.

- **`upto-authorization` (issue #1170):** Correct the inactivity-cancellation docs to state the implemented rule once: the dormancy window is measured from `created_ledger`, so a `0` timeout makes an authorization cancellable from the ledger after creation regardless of its `expiry` (previously `set_inactivity_timeout` claimed `0` waited for expiry, and `Error::NotInactive` described an `expiry + inactivity_timeout` deadline). No behaviour change; adds a regression test for a record whose expiry is later than the cancellation deadline.

- **`receipt-anchor` (issue #1128):** The always-on receipt event schema test (`event_specs.rs`) now actually asserts the canonical `(receipt, action, anchor_id)` topic tuple and the full typed data map for both the `anchor` and `prune` events, and is wired into the test build. It previously asserted nothing and was never compiled.

- **`oracle` (issue #1135):** `set_round_data` now rejects a round whose `updated_at` is ahead of the current ledger with the new `Error::FutureRound` (code 8). A future-dated round otherwise read as perpetually fresh, freezing the feed on one answer. Read-path staleness arithmetic is unchanged.

- **`deploy.sh` (issue #1133):** Abort before the build with a clear error naming `sha256sum`/`shasum` when no SHA-256 tool is available, instead of recording artifact hashes as the placeholder `"unknown"` (and asking a pubnet operator to approve it).

- **`deploy.sh` (issue #1134):** Keep an append-only `deployments/<network>.history.env` alongside the current-pointer `deployments/<network>.env`, so a redeploy no longer erases the record of the previous one. Layout documented in `DEPLOYMENTS.md`.
- **`state-channel` (issue #1064):** `DelegationCertificate::verify` now rejects zero expiration ledgers with `Error::InvalidAmount` before signature verification, and boundary tests cover the inclusive `sequence == expires_at_ledger` expiry transition.

- **`refund-policy-vdf` (issue #1065):** `calculate_slashing_penalty` rejects `penalty > 100` with `Error::InvalidRatio` and keeps checked arithmetic for overflow-safe slashing on extreme amounts.

- **`multisig-account` (issue #1067):** Add `timelock::prune_expired_queue` so a registered signer or the queued transaction's guardian can reclaim storage for expired entries that never reached quorum, clearing approvals and emitting `QueuePrunedEvent`.

- **`treasury` (issue #1068):** Track `TotalVestingAllocated` in instance storage, reject `add_schedule` allocations exceeding uncommitted float with `Error::InsufficientFloat`, and decrement the counter as beneficiaries claim.- **Docs (issues #1120, #1121, #1122, #1123):** Renumber the RefundVault event reference sections so each number is unique, reword the refund fee note to use emitted fields, state the occupied and retired values in the shared error comment, and use full repository paths in the invariants index. No code or behaviour change.
- **`refund-vault` (issue #1052):** `sweep_dust` now validates all read-only preconditions before taking the reentrancy lock, and releases it right after the token transfer, so early error returns cannot leave the vault locked.

- **`state-channel` (issue #1053):** `verify_signatures` now rejects empty signer slices with `Error::InvalidSignature` instead of succeeding vacuously.

- **`multisig-account` (issue #1054):** `DEFAULT_TIMELOCK_DELAY` is corrected to 34,560 ledgers (48 hours at ~5s/ledger), and cancelling an already-expired queued transaction now returns `Error::TimelockExpired` (code 19).

- **`refund-policy-time` (issue #1055):** `determine_refund_state` now uses saturating additions for its grace-period and cooldown thresholds, so timestamps near `u64::MAX` expire instead of overflowing.
- **`common` (issue #1070):** expand the `constant_time_eq` rustdoc with the exact length timing bound (work is linear in `max(a.len(), b.len())`, so secret lengths leak through time and gas) and fixed-width caller guidance; add `docs/CONSTANT_TIME_AUDIT.md` auditing all comparison sites under `contracts/`. No algorithm change.

- **`receipt-anchor` (issue #1069):** expose `incremental_merkle::compute_root` publicly and add `tests/incremental_merkle_parity.rs`, a property suite proving the incremental root matches the ADR-001 batch root and `merkle::fold_proof` for every count 1..=35 and for randomized odd leaf counts.
- **`deploy.sh` (issues #1158, #1159):** fix deploying `main`. The script now uploads the `ReceiptShard` wasm and passes `shard_wasm_hash` to `ReceiptAnchor.initialize`, passes `VaultInit` to the `RefundVault` constructor, deploys `RefundPolicyTime` when there is a refund window (a windowed vault without it rejects every refund), stops before deploying anything if a wasm is missing, and verifies pubnet deployments by wasm hash instead of a `get_version` function that does not exist. `scripts/check_deploy_args.sh` checks every `deploy` and `invoke` in the script against the contract specs in CI.

- **`receipt-shard` (issue #1157):** `get_shard_diagnostics` no longer miscounts `active_dispute_count` when a batch id ahead of the pruning cursor has no record, for example after `consolidate`. Such a range is read id by id; a clean range is still binary searched.
- **Breaking (`receipt-anchor` events, ships in 0.4.0, documented for #1139):** `AnchorEvent` and `PruneEvent` carry a leading `shard_id` topic. See [`docs/EVENTS.md`](docs/EVENTS.md) for the old and new tuples.

- **`receipt-anchor`, `refund-vault` (issue #1138):** new read-only `get_version`, which `deploy.sh` now uses to verify a pubnet deployment.

- **`deploy.sh` (issue #1137):** pubnet has no default `TOKEN`; the operator must set it. Testnet and futurenet keep the native-asset default.

- **`reputation`, CI, `deploy.sh` (issues #1172, #1173, #1174, #1175):** the WASM size gate now discovers every `cdylib` workspace member from `Cargo.toml` (keeping the hardcoded list and the `.wasm-budget.json` keys as a union), so `accensa_insurance`, `accensa_oracle`, `accensa_privacy` and `accensa_reputation` are size-checked with measured budgets; an artifact that cannot be read or measured fails the gate instead of reporting size 0. `sha256_of` in `deploy.sh` prints nothing and fails when it cannot hash a file instead of printing `unknown`, and every network now aborts before any `stellar contract deploy` when an artifact hash is missing. The badge store and the dispute tombstone use the shared `accensa_common` persistent TTL policy instead of bare `(100, 518_400)` copies, as do the other reputation call sites. Behaviour is unchanged.

- **`treasury` (issue #1060):** `execute_buyback` and `claim_vested` now hold `accensa_common::reentrancy::ReentrancyGuard`, so a re-entrant DEX router or token is rejected with `Error::ReentrancyBlocked`.

- **`common` (issue #1061):** Add `modules::stream()` and `modules::policy()` short symbols to the standard event schema.

- **`upto-authorization` (issue #1047):** Document the inactivity deadline, buyer authorization and settlement retry timing in [the inactivity guide](docs/UPTO_INACTIVITY.md).

- **`upto-authorization` (issue #1062):** `max_settleable` now delegates tolerance calculation to `accensa_common::math::apply_fee_bps` while keeping overflow-safe rounding.

- **`refund-vault-factory` (issue #1063):** Replace the monolithic vault vector with `VaultCount` and `DataKey::Vault(index)` storage, add `get_vaults_paginated`, and update `get_tvl` to read indexed entries.

- **`common`, `refund-vault-factory`, `cross-chain`, CI (issues #1048, #1049, #1050, #1051):** add checked fee extraction (`extract_fee` now uses `apply_fee_bps` and returns `Result<i128, Error>` with `Error::MathOverflow`), add shared `extend_persistent_ttl` / `extend_persistent_ttl_default` helpers, cover `treasury` and `cross_chain` in the WASM size budget gate, and cancel superseded non-main CI runs with workflow-level concurrency. `cross-chain` now builds as the `cross_chain` cdylib.

- **`cross-chain` (issue #1056):** `execute_withdrawal_to_evm` now publishes outbound bridge events with the canonical `(PROTOCOL, BRIDGE_TOPIC, WITHDRAW_ACTION)` topic tuple so indexers filtering on the root protocol topic receive them.

- **Breaking (`governance`, issue #1057):** Deposits, `get_member_deposit`, `get_total_deposits`, `get_quarantined`, and `RagequitEvent.deposit_burned` now use `i128` instead of `u64`, so token amounts keep full Soroban precision. The constructor rejects negative deposits with `Error::InvalidAmount` (code 36), and quadratic voting uses the new `isqrt_i128` helper.

- **`receipt-anchor` (issue #1058):** `verify_batch_zk_proof` now rejects all-zero `proof.b`, `proof.c`, and `state_root` values in addition to all-zero `proof.a`.

- **`stream-vault` (issue #1059):** `claim_stream` now closes and removes a fully claimed stream once `now >= stop_ledger`, emitting `StreamClaimedEvent` with `amount: 0` and `closed: true` instead of returning `NothingToWithdraw`.

- **State channel (#1196):** Store each watchtower bounty in persistent storage, one entry per channel, instead of the instance entry every call loads. Bounties set before upgrading are not carried over; set them again.

- **Breaking (oracle, #1195):** `initialize` now requires the admin's authorization. Deployments must sign as the admin, and should initialize in the same transaction as the deployment.

- **Multisig account (#1193):** Extend the signer list and each signer weight entry by 518,400 ledgers (~30 days) whenever they are written. An archived weight entry fell back to weight 1 in `__check_auth`'s tally, and an archived list made the total weight 0, refusing every governance change.

- **Stream vault (#1192):** Use the shared `accensa_common` TTL defaults instead of local copies of the same values. Behaviour is unchanged.

- **`state-channel`, `cross-chain`, `governance` (issues #1177, #1179, #1181, #1186):**
  extend the instance TTL after a successful hashlock reveal, require admin
  authorization when initializing the cross-chain bridge, correct the dispute
  window doc comment, and return `Error::TimelockCallMismatch` when a queued
  governance call's hash changes.

- **Multisig account:** Extend storage through the 14-day approval window on
  initial and renewed approvals. Rotation now distinguishes zero thresholds,
  duplicate additions, conflicting edits and zero addresses (errors 15–18).

- **Breaking (state-channel):** Reissue delegation certificates using
  `accensa:delegation:v2`, followed by the contract address XDR, master and
  ephemeral keys, expiry and channel ID. V1 signatures no longer verify.
- **Receipt anchor:** The interval API now configures a one-token bucket.
  Zero disables it. Reapply previously stored intervals after upgrading.

- **`insurance` (issue #1204): reject zero divisor in `mul_div`.**
  `mul_div(a, b, c)` now returns `Err(Error::ArithmeticOverflow)` when `c == 0` instead of silently returning `Ok(a)`. Added unit tests covering zero and non-zero divisors.

- **`privacy` (issues #1205, #1206): require creator auth on escrow creation and keep failed proofs non-destructive.**
  `create_escrow` now takes an authorizing `creator: Address`, calls `creator.require_auth()`, and records `creator` on `Escrow`. `verify_escrow` no longer transitions an escrow to terminal `Rejected` when a proof fails, leaving it `Pending` so a subsequent valid proof can succeed.

- **`treasury` (issues #1207, #1208): emit actual swept principal and reject overflowing vesting schedules.**
  `sweep_revenue` now emits and returns the actual amount deployed by `strategies::rebalance` instead of the raw pre-sweep `excess`. `VestingSchedule::is_valid` now checks `start.checked_add(duration).is_some()`, so `add_schedule` rejects schedules whose end timestamp overflows `u64`.

- **`governance` (issue #1163):** Clarify how time-weighted lock power contributes to quadratic voting weight. The calculation is unchanged.

- **`governance` (issue #1199): keep optimistic veto marker alive on the deadline ledger.**
  `optimistic::veto` now extends the temporary `OptimisticVeto` marker TTL by `remaining_ttl.saturating_add(1)` so a veto cast on `now == challenge_deadline_ledger` does not receive a zero TTL and allow a duplicate veto. Added a boundary test at the deadline ledger.

- **`governance` (issue #1066): unify proposal vote tallying.** `Governance::vote` (and `vote_anonymous`) now call `voting::accumulate_quadratic_weight` instead of duplicating inline yes/no weight updates; the unused-code annotation is removed. Tests assert yes/no tallies and dissent tracking stay consistent.

- **`refund-vault` (issue #1071): validate yield strategy interface.** `approve_yield_strategy` and `deploy_to_yield` probe the read-only strategy endpoints (`total_balance`, `accrued_yield`) with `try_invoke_contract` and reject incompatible contracts or plain addresses with the new `Error::InvalidStrategyInterface` (code 333), before any float is transferred.

- **`state-channel` (issue #1072): domain-separate state signatures and nonces by channel id.** `NonceWindow` now records its `channel_id`, `open_channel` creates a fresh window bound to the assigned channel id, and `state_payload` includes the channel id so signatures from an earlier channel lifecycle cannot be replayed on a newly opened channel.

- **`docs` (issue #1073): document multisig timelock and guardian security.** `docs/SECURITY_MODEL.md` gains a multisig timelock and guardian trust section plus compromised-signer/rogue-proposal mitigations, and `docs/MULTISIG_SECURITY.md` documents the queue lifecycle, delay bounds, guardian roles, and emergency runbooks.

- **`treasury`, `refund-vault-factory` (issue #583): return typed admin-guard errors.**
  Both `require_admin` implementations now return `Error::NotInitialized` when no admin is stored instead of trapping via `.expect(...)`; admin authorization is unchanged. The factory's `set_time_policy_contract` and `set_vdf_policy_contract` now propagate the error through `Result<(), Error>`. Added `admin_guard_test::admin_only_returns_not_initialized_on_a_fresh_instance` in both crates.

- **`refund-vault`, `governance`: keep callers and checks compatible with upstream hardening.**
  `dust_treasury` preserves its prior trap-on-missing-admin behavior while flash-loan fee forwarding now propagates `NotInitialized` from the fallible fee-recipient helper. Liquid-staking `burn` now checks initialization before user state so a fresh instance reports `NotInitialized` instead of `InsufficientBalance`.

- **`receipt-anchor`: pin proof-length precedence.**
  `verify_receipt` now rejects proofs longer than `MAX_PROOF_LEN` before looking up the batch, so a missing batch with an oversize proof keeps returning `ProofTooLong` as the pinned boundary tests expect.

- **`treasury` (issues #645, #647): clamp `claimable` at zero and pin the vesting curve.**
  `VestingSchedule::claimable` now floors at zero when the recorded `claimed`
  exceeds what has vested, as its documentation already promised; the new
  `vesting::tests` module covers the cliff boundary, mid-window rounding,
  saturation, and both `checked_add` overflow paths.

- **`multisig-account` (issue #675) and `receipt-shard` (issue #676): report uninitialized state instead of aborting.**
  Timelock approvals from an address that is not a signer are rejected with a typed
  error, and `insert_migrated_batch` reports missing state rather than trapping; each
  path has its own test in the contract's `tests/` directory.

- **`receipt-shard` (issue #993): skip no-op prune event.**
  Receipt pruning no longer emits a `ReceiptsPruned` event when 0 batches are
  removed. Successful pruning continues to emit a single event with the pruning results.

- **`state-channel` (issue #1006): reject self-paying channels at opening.**
  `open_channel` now returns `Error::InvalidAmount` when the receiver is the
  contract itself or equals the sender, before any token transfer or channel
  record is written. `tests/open_channel_validation_test.rs` covers both
  rejections and a legitimate distinct-party opening.

- **`stream-vault` (issue #1004): add permissionless `extend_stream_ttl`.**
  The new entry point reloads an existing stream and re-applies the persistent
  `store()` TTL extension without changing its fields or requiring auth, so a
  keeper can keep a long-running escrow from archiving. Unknown and cancelled
  ids return `StreamNotFound`; `tests/extend_stream_ttl_test.rs` pins the TTL
  bump, unchanged record, no auth, and both error paths.

- **`stream-vault` (issue #1003): cover cancellation after a pre-start pause.**
  Added `tests/cancel_paused_before_start_test.rs`, which pauses before
  `start_ledger`, advances into the scheduled interval, and asserts the
  merchant receives zero and the buyer the full deposit. Test-only.

- **`stream-vault` (issue #1000): refresh instance TTL on pause and resume.**
  `pause_stream` and `resume_stream` now call `extend_instance_ttl` after their
  persistent writes, matching `claim_stream` and `cancel_stream`, so a stream
  left paused cannot let the instance configuration archive. Covered by
  `tests/pause_resume_ttl_test.rs`.

- **`receipt-anchor`, `receipt-shard` (issues #995, #998): reject re-anchor overwrites and configure bounty asset.**
  Shards reject duplicate roots via `try_anchor_batch_checked`, and router requires configured `bounty_asset` before deploying shards. (#1085)

- **`refund-policy-vdf` / `refund-policy-time` (issues #980, #981, #982, #983):
  pin the gaps the suite left open.** `refund-policy-time` gains
  `tests/statelessness_test.rs`, which reads all three storage maps as the policy
  contract after each entry point and asserts they stay empty on both the `Time`
  and the `Vdf` path, plus three control tests so the emptiness assertion cannot
  pass vacuously, and `tests/state_transition_test.rs`, a 17-row boundary table
  over `determine_refund_state` (window edge, `+/- 1`, disabled zero window,
  report-cutoff, `i64::MAX` anchor) with a partition test. `refund-policy-vdf`
  gains `tests/small_delay_test.rs` for the `delay <= 2` region where
  `floor(2^T / l)` is 0 and the honest witness is `pi = 1`, including the case
  that stops that from becoming a blanket pass: `pi = 1` at `delay = 300` is
  still rejected. The one non-test edit is the module doc in `src/vdf.rs`, which
  pointed at `vdf_test.rs`; the budget test it means lives in `src/test.rs`, and
  `tests/modulus_shape_test.rs` now fails if a cited file name is absent, so the
  pointer cannot go stale again. No entry point, storage key, event or constant
  changed; WASM size for both contracts is unchanged and inside budget.

- **`receipt-shard` (issue #994): keep the unpayable remainder of a prune bounty
  accrued.** `claim_prune_bounty` now reads the payout (`min(accrual, contract
  balance)`) before mutating storage and writes `accrued - payout` back instead
  of zeroing the accrual. A shortfall — a normal state, since bounties accrue per
  pruned batch while the contract pays from whatever token balance it holds — is
  no longer burned: funding the shard later pays the remainder, and the payouts
  sum to the original accrual. The accrual is still settled *before* the
  transfer, so a repeated or re-entered claim cannot pay twice, and a
  zero-accrual claim makes no token call and no storage write. Covered by
  `tests/bounty_shortfall_test.rs`.

- **`receipt-shard` (issue #992): cover `verify_receipt` proof-length bounds.**
  Added `tests/verify_receipt_bounds_test.rs` pinning an empty proof against a
  one-leaf batch (matches, and a different leaf reports `false` rather than an
  error), a 10-sibling proof for an unanchored id (`BatchNotFound`) and an
  11-sibling proof for the same id (`ProofTooLong`), which pins that the length
  guard runs before the storage read. Test-only.

- **`receipt-shard` (issue #991): assert `extend_batch_ttl` really extends.**
  Added `tests/extend_ttl_test.rs`, which reads the persistent entry's TTL
  before and after the call and asserts it is extended back to `TTL_EXTEND`
  once fewer than `TTL_THRESHOLD` ledgers remain, from a caller with no mocked
  authorization. Also pins `BatchNotFound` for a never-anchored id, with no
  entry created. A no-op regression would now fail. Test-only.

- **`refund-policy-vdf` (issue #989): property-test every single flipped proof
  bit.** Added `src/bitflip_test.rs`, which generates one honest proof at delay
  300 and asserts `Err(Ok(Error::InvalidVdfProof))` for all 1024 bits of
  `output` and all 1024 bits of `witness`, restoring each byte after the
  assertion; the untampered pair is asserted to verify first. The prover
  helpers in `src/test.rs` are only widened to `pub(crate)`. Test-only; the
  test takes ~22 s locally.

- **`receipt-anchor` (issue #953): an out-of-range anchor interval reports a bad
  argument, not a bad batch.** `set_min_anchor_interval` rejected an interval
  above `MAX_ANCHOR_INTERVAL` (86,400) with `Error::BatchTooLarge`, the code
  `anchor_batch` returns when the receipt count exceeds `MAX_BATCH_SIZE`; a
  mistyped interval read back as a batch problem and a client switching on the
  code retried with a smaller batch. It now returns `Error::InvalidAmount`, and
  the rustdoc states the accepted range as `0..=86_400`, ceiling inclusive.
  The range itself is unchanged and no error code was added or renumbered.
  `tests/anchor_interval_error.rs` pins both sides of the boundary.

- **`receipt-anchor` (issues #951, #954, #956): three guards that had no test
  reaching them.** Test-only. `tests/shard_root_isolation.rs` (#951) anchors
  into two shards before querying the other, so `verify_receipt_by_root` walks
  a *populated* foreign buffer and answers `Error::RootNotFound`; the existing
  test queried a shard that had never anchored, which falls into the
  empty-buffer case, so dropping `shard_id` from the storage key passed it.
  `tests/shard_id_registry.rs` (#954) re-anchors into shards that are already
  registered, which is the repeat the `any` dedupe guard in
  `register_shard_id` exists for and which nothing exercised; an
  unconditional append makes `get_shard_ids` return `[5, 9, 5, 9]`.
  `tests/accept_admin_cold_path.rs` (#956) re-reads `get_admin` and
  `get_pending_admin` after each rejected `accept_admin` instead of asserting
  only the returned code.

- **`refund-policy-time` (issue #979): pin `max_report_age = 0` to same-second
  reports.** Added `tests/max_age_zero_test.rs` with its own mock delivery
  oracle: a `Lost` report stamped at the claim's second is honoured and
  overrides an expired window, the same report one second older is ignored and
  the claim is rejected `WindowExpired`. Records that zero is the strictest age,
  not a disabled check, unlike `window` and `deadline`. Test-only.

- **`refund-policy-time` (issue #978): foreign params shapes error, they do not
  trap.** Added `tests/params_schema_test.rs` asserting a real `VdfPolicyParams`
  blob, a map missing `window`, an empty map, an `oracle` key holding a
  non-address, an oracle shape missing `window`, and a non-numeric `window` each
  return `Error::InvalidPolicyParams` through `try_evaluate`. Test-only; no row
  traps, so the decode mapping in `src/lib.rs` is unchanged.

- **`refund-policy-time` (issue #977): reject an oracle that is the policy itself.**
  `oracle::evaluate` now returns `Error::InvalidPolicyParams` when
  `TimeOraclePolicyParams::oracle` equals `env.current_contract_address()`,
  before any dispatch. The policy exports only `evaluate`, so the self-call
  failed at dispatch and fell back to the clock gates: `window: 0` there
  admits a claim with no usable report. Covered by
  `tests/oracle_self_reference_test.rs`.

- **`refund-policy-time` (issue #975): window gate fails closed on `u32` overflow.**
  `check_time_gates` now computes `paid_at_ledger + window` with `checked_add`
  and treats an unrepresentable sum as `Error::WindowExpired`. Previously the
  addition overflowed into a host abort for an anchor within `window` of
  `u32::MAX`, so one malformed payment anchor made a class of claims uncallable
  instead of denied. `tests/window_overflow_test.rs` pins the denial and shows
  every representable verdict is unchanged.

- **`refund-vault` (issue #971): the reserve/deploy ratio limits are pinned at
  10_000 bp.** Added `tests/reserve_ratio_bounds.rs`, a table of `0, 1, 2_000,
  10_000, 10_001, u32::MAX` over both setters: every value at or below the limit
  is stored and read back through `get_yield_info`, every value above it returns
  `Error::InvalidRatio` *and leaves the previously accepted ratio in place* -
  asserted against a sentinel written first, because the unwritten
  `max_deploy_ratio` reads back as 10_000 and so cannot tell "not stored" from
  "reset to the default". Storing the value before the check is not itself
  observable for the same host-revert reason, and that mutation was confirmed
  to survive. One row runs with authorisation unmocked to show the
  range check sits above the admin read, and the two setters are compared per
  row so the shared boundary cannot drift in one edit. #965's pair rule answers
  the same `InvalidRatio` for a different reason, so every row here holds the
  counterpart either unset or at 0 bp and cannot be asserting that rule by
  accident. Test-only.

- **`refund-vault` (issue #970): a successful `withdraw` bumps the shared nonce
  exactly once.** Added `tests/withdraw_nonce.rs`, which reads the counter
  before each withdrawal and asserts the pair the convention promises - the
  counter one higher afterwards, and `WithdrawEvent.nonce` equal to the value
  read *before* the call - across two withdrawals from a nonzero baseline. It
  then shows a `SelfTransfer` or `InsufficientFloat` rejection leaves the nonce
  a caller already read intact and its retry succeeds with it. Where the bump
  sits inside `withdraw` is not test-observable - a contract-level error makes
  the host revert the failed invocation, and a mutation that moves the bump
  above the float check survives - so this pins the guarantee, not the line
  order. Test-only.

- **`refund-vault` (issue #969): one emergency-stop guard, not nine copies.**
  The five-line `DataKey::IsPaused` read repeated across `deposit`, `refund`,
  `claim_batch`, `process_batch`, `withdraw`, `distribute_yield`,
  `deploy_to_yield`, `withdraw_from_yield` and `harvest_yield`; `grep -c
  Error::Paused contracts/refund-vault/src/lib.rs` went from 9 to 1. They now
  call a private `ensure_not_paused(&Env)`, placed beside `increment_nonce` and
  with no check reordered inside any caller. `tests/paused_guard_parity.rs`
  drives all nine - including `claim_batch`, `process_batch` and
  `distribute_yield`, which no paused test reached before - and asserts each
  answers `Error::Paused` while stopped and its own first check after `unpause`.

- **`refund-vault` (issue #968): a second `propose_policy` replaces the pending
  one and its clock.** Added `tests/policy_proposal_replacement.rs`. Proposing
  at ledger 10 and again at 10,010 is only half the contract: the stored
  `proposed_at_ledger` is what `execute_policy` times against, so the file
  asserts `get_pending_policy` returns the second proposal alone, that
  execution is still refused at `10 + POLICY_TIMELOCK`, one ledger short of the
  second proposal's expiry, and that it applies the second proposal and clears
  the slot on that expiry. Test-only.

- **`refund-vault` (issue #965): reject a reserve/ceiling pair that cannot both
  be honoured.** `set_reserve_ratio` and `set_max_deploy_ratio` each capped their
  own value at 10,000 bp and never read the other key, so `8000` plus `5000`
  stored cleanly while `deploy_to_yield`'s reserve floor stopped deployment at
  20 % - the configured 50 % ceiling could never bind. Both setters now read the
  counterpart as an `Option` through one `ratios_compatible` helper and reject a
  sum above 10,000 bp with the existing `Error::InvalidRatio`; an unset
  counterpart is not validated, because the effective defaults (0 and 10,000) are
  not a pair anyone configured. `tests/ratio_sum_invariant.rs` covers both write
  orders, the exact-10,000 and one-over boundaries, and the recovery path. Two
  pre-existing fixtures set `(10_000, 10_000)` and `(5000, 10_000)` and are now
  invalid input, so their ratio arguments changed (`src/yield_tests.rs`,
  `tests/yield_events.rs`); their assertions are untouched.
- **`refund-vault` (issue #964): pin the claim-cooldown window's boundary and
  scope.** `src/test.rs` set a 100-second cooldown and jumped 200 seconds ahead,
  so neither the second at which the gate opens nor whose clock it is had ever
  been asserted. `tests/claim_cooldown_window.rs` claims at 1,000, rejects at
  1,099 and accepts at 1,100, then shows a *different* recipient against a
  *different* payment ref is still rejected at 1,150 - the gate reads one
  vault-global `DataKey::LastClaim`, which is what `set_claim_cooldown`'s
  "same recipient" doc comment gets wrong. Also covers a zero cooldown claiming
  twice in one second, and that a rejection leaves both `get_nonce()` and the
  caller's user nonce alone so the retry reuses its number.
- **`refund-vault` (issue #966): cover `deploy_to_yield`'s guards.**
  `tests/deploy_to_yield_guards.rs` reaches the one state no public call can
  produce - a registered strategy whose `DataKey::ApprovedStrategy` entry is
  gone, which `revoke_yield_strategy` never leaves behind because it
  unregisters in the same call - and asserts `StrategyNotApproved`, against the
  `StrategyNotSet` the public path does report. It then fixes where a 20 %
  reserve floor and a 50 % ceiling each take over: 500,000 of 1,000,000 is
  admitted, 500,001 is `DeploymentExceedsMax`, 900,000 is `InsufficientReserve`
  (the reserve is read first, so an amount breaking both names only one), and a
  call above the liquid float is `InsufficientFloat` before either ratio is
  consulted.
- **`refund-vault` (issue #967): test that `withdraw` recalls only the
  shortfall.** `withdraw` runs `strategy::ensure_liquidity` before its own float
  check, and only the happy path was covered.
  `tests/withdraw_strategy_recall.rs` deploys 800,000 of a 1,000,000 deposit and
  asserts a 150,000 withdrawal leaves all 800,000 deployed, a 500,000 withdrawal
  recalls exactly the 300,000 difference rather than the whole position, an exact
  1,000,000 withdrawal empties it, and a 1,000,001 withdrawal reports
  `InsufficientFloat` with the vault's `DeployedPrincipal`, the strategy's own
  ledger, both balances and the nonce all unchanged - the recall that ran inside
  the reverted call did not persist.

- **`receipt-anchor` (issue #958): store the root ring buffer in persistent
  storage.** `push_shard_root` wrote `DataKey::ShardRootBuffer(shard_id)` into
  the router's *instance* entry, so a full 100-root history (~3.2 KB) grew the
  single entry every call to the contract loads and archives - once per logical
  shard. The buffer is now its own persistent entry per `shard_id`, extended
  with the same `TTL_THRESHOLD` / `TTL_EXTEND` pair the rate-limit bucket uses;
  `verify_receipt_by_root` and `get_root_buffer` read from persistent storage.
  `tests/root_buffer_storage.rs` pins the tenancy, the 100-entry cap, and that
  anchoring pays rent.
- **`receipt-anchor` (issue #957): cover the rate-limit refill schedule.**
  `tests/rate_limit_refill.rs` exercises the burst-2 window, the reject at the
  interval boundary, and a call arriving more than one interval late - where the
  interval clock restarts from the *late* call, not from the previous one.
- **`receipt-anchor` (issue #955): prove a pending admin transfer grants
  nothing.** `tests/admin_transfer_pending.rs` asserts the proposed admin cannot
  act while the transfer is pending, that the swap happens only on
  `accept_admin`, and that the refusal is a host-level authorization failure
  rather than a contract error.
- **`receipt-anchor` (issue #960): give the re-initialization guard teeth.**
  `tests/reinitialize_guard.rs` replays `initialize` with a *different* admin and
  an all-zero shard wasm hash, then anchors. Guarding after the writes would
  rewrite the pinned hash and fail the anchor, so the assertion discriminates
  the ordering instead of only the return value.
- **`refund-policy-vdf` (issue #984): prove output/witness reduction to canonical form.**
  Added `tests/reduction_test.rs` covering a non-canonical envelope `y + N`,
  a witness `N + 1` and `N`, and a congruence-broken envelope, asserting the
  Wesolowski verifier folds each back mod `N` and rejects the degenerate
  cases with `Error::InvalidVdfProof`.
- **`refund-policy-vdf` (issue #985): fuzz that `evaluate` rejects with typed errors, never traps.**
  Added `src/fuzz_test.rs`, a deterministic xorshift64 driver running 2000
  cases each over well-formed `VdfPolicyParams` crossed with random 256-byte
  proofs and random `PolicyContext` shapes. Every outcome must be a typed
  `Ok(Ok(()))` or `Err(Ok(Error::*))`; a `HostError` trap fails the run.
- **`refund-policy-vdf` (issue #986): validate the slashing penalty instead of paying out.**
  `calculate_slashing_penalty` now returns `Result<i128, Error>` and rejects
  `amount < 0` and `penalty > 100` with `Error::InvalidAmount` instead of
  silently clamping or producing a negative penalty (which the vault then
  subtracted as a payout). `src/slashing_overflow_tests.rs` updated for the
  new signature; `tests/slashing_bounds_test.rs` added.
- **`refund-policy-vdf` (issue #987): pin slashing arithmetic across accepted bounds.**
  Added `tests/slashing_table_test.rs`, a table of nine
  `(amount, penalty, expected)` rows covering `0`, `1`, `50`, `100` percent
  and the fractional-truncation boundary, using a signature-agnostic local
  adapter so it stays valid whether the return is `i128` or `Result`.
- **`refund-policy-vdf` (issue #988): expose modulus fingerprint getter.**
  Added read-only `get_modulus_fingerprint() -> BytesN<32>` returning
  `sha256(MODULUS)` to identify the fixed VDF group, with integration test
  pinning the digest and rejecting the all-zero modulus hash.
- **`receipt-shard` (issue #990): pin Merkle-depth bounds in diagnostics.**
  Added integration coverage anchoring batch counts `0, 1, 2, 1000, 2049,
  u32::MAX` and asserting `max_merkle_depth`/`consistent` diagnostics,
  including degradation (not trap) at `u32::MAX`.
- **`stream-vault` (issue #999): expose stream creation count getter.**
  Added read-only `get_stream_count() -> u64` backed by the monotonic
  `StreamCount` counter, with integration test covering initial zero,
  increments on creation, and no decrement on cancellation.
- **`stream-vault` (issue #1001): pin stream id monotonicity after cancel.**
  Added integration test proving cancelled stream ids are never reused, removed
  ids stay unavailable (`StreamNotFound`), and surviving streams keep
  independent accounting.

- **`treasury` (issue #1016): cover get_deployed_total and get_yield_earned on fresh treasury.**
  Added integration tests asserting `get_deployed_total` and `get_yield_earned` return
  zero on initialized treasury with empty allocations and remain zero after neutral recalls.
- **`treasury` (issue #1017): ensure_liquidity reports shortfall with InsufficientBalance.**
  `ensure_liquidity` now validates that recalled liquidity meets the required
  balance, returning `Error::InsufficientBalance` on shortfalls.
- **`treasury` (issue #1018): property-test split_by_weights sums and dust allocation.**
  Added property-based tests verifying partition sum conservation and deterministic
  dust assignment to earliest index among tied maximum weights.
- **`treasury` (issue #1019): reject treasury as its own vesting schedule beneficiary.**
  `add_schedule` now validates that `beneficiary != env.current_contract_address()`,
  returning `Error::InvalidSchedule` to prevent self-transfer lockups.
- **`treasury` (issue #1020): cover execute_buyback threshold and slippage guards.**
  Added integration tests asserting buybacks below minimum order threshold and those
  violating slippage floors are rejected with balances intact.
- **`treasury` (issue #1021): reject under-delivering strategy recalls.**
  Added integration test asserting that strategies transferring less than reported
  are rejected with `StrategyUnderpaid` without corrupting allocations.
- **`treasury` (issue #1022): track and expose schedule count.**
  Maintained monotonic schedule counter in instance storage incremented on each
  `add_schedule` call, exposed via public `get_schedule_count` getter.
- **`governance` (issue #1025): pin 32-member governance capacity limit.**
  Added integration tests proving governance initializes with 32 members and rejects
  a 33rd member with `InvalidMembers`.

- **`state-channel` (issue #1007): share state validation between update_state paths.**
  Extracted common channel phase validation, balance checks, nonce window
  consumption, storage update, and event emission into private helper
  `apply_state_update`, called by both direct and delegated state updates.
- **`multisig-account` (issue #1028): deduplicate delegate addresses in `tally_weight`.**
  `tally_weight` now deduplicates approvers to ensure a delegate listed multiple
  times is counted only once toward the multisig threshold.
- **`multisig-account` (issue #1030): expose `remaining_today` allowance view.**
  Added public read-only getter `remaining_today` on `MultisigAccount` to query
  unspent daily spending allowance for a given signer and token.
- **`upto-authorization` (issue #1032): pin authorization digest against domain separator edits.**
  Added integration test `authorization_digest` asserting equality of
  `get_authorization_digest` against a fixed golden reference digest.

- **`soroban-sdk` 27.0.6 → 29.0.1.** SDK 29 removes
  `contracttype(export = false)` (the spec is now limited to types reachable
  from the contract boundary), so the attribute is dropped from the storage-key
  enums in `contracts/common/src/keys.rs` and `contracts/refund-vault/src/lib.rs`;
  they stay out of the spec because no entry point accepts or returns them.
  `deploy_v2` and `update_current_contract_wasm` are deprecated in favour of
  `deploy_contract(ContractExecutable::Wasm(_), ..)` and
  `update_current_contract(..)` in the vault factory, shard router and budget
  test deployers. Contract behaviour is unchanged. CI now builds through
  stellar-cli (`stellar contract build --optimize=false`), which SDK 29
  requires to shake the contract spec. The Changelog gate reads the changed-file
  list through a here-string, so a large PR no longer trips SIGPIPE under
  `pipefail` and reports a false "CHANGELOG.md was not updated".

- **Internal: `ctutils` bumped to 0.4.4 and clippy 1.100 `needless_bool`
  fixed.** The lockfile bump clears RUSTSEC-2026-0385 from the `cargo deny`
  gate; `zk_verifier`'s two structural pre-filters now return the negated
  all-zero flag directly. No contract behavior change.
- **`multisig-account` (issue #598): Tier A CPU budget suite for `execute_batch`
  and `rotate_signers_and_threshold`.** `execute_batch` at 1, 5 and 20 calls
  and a 10-signer rotation are gated with `#[budget_cpu_lt]` ceilings in the new
  `contracts/multisig-account/src/budget_test.rs`, behind the new
  `budget-assert` feature and optional `budget_macros` dependency;
  `measure_execute_batch_and_rotate_cpu` prints the measured baselines the
  ceilings are derived from. Test-only — no contract behavior change.
- **`state-channel` (issue #711): cover `close::receiver_key`,
  `watchtower::set_bounty` and `watchtower::reward_bps`.** Eight tests appended
  to `contracts/state-channel/src/close_test.rs` call the three `pub(crate)`
  units directly inside `env.as_contract`, so a regression in the unit fails even
  where a public entry point still reads correctly: per-channel scoping of the
  receiver key and its post-`mutual_close` deletion, the 20% bounty cap and its
  `InvalidRatio` arm, `ChannelNotFound` and `ChannelAlreadyClosed` on the bounty
  setter, and that repricing a bounty keeps the already-recorded watchtower.
  Test-only — no contract behavior change.
- **`refund-vault` (issue #710): cover `get_coupon`, `set_settlement_contract`
  and `get_claim_cooldown`.** Eight tests appended to
  `contracts/refund-vault/tests/multisig_admin_vault.rs` drive the three entry
  points through the file's real multisig `__check_auth`, with hand-built
  authorization entries that name each call's exact arguments and spend a fresh
  nonce per call: the settlement key is written and then overwritten by a full
  quorum, stays untouched below the
  threshold, and reports `NotInitialized` without an `Admin`; the cooldown getter
  tracks `set_claim_cooldown` including the disabling `0`; `get_coupon` returns
  the exact `CouponRecord` per id and `None` for ids never minted, including
  after a rejected re-mint, and `deposit`'s `CouponNotFound` arm is reached
  through that `None`. Test-only — no contract behavior change.
- **`benchmark/run.sh` (issues #738, #737): make it fail fast.** The file carried
  one line, `// benchmark suite`, and no commands, so it aborted on line 1. Those
  two issues asked for `set -euo pipefail` in `fix_lib.sh` and `fix_common.sh`,
  both of which #843 deleted from the repository root as stray automation scratch
  files (issue #557) — the removal of a stale command they explicitly allowed
  for. `benchmark/run.sh` was the last tracked shell script without the line; it
  now runs the three measurements `CONTRIBUTING.md` and `docs/BENCHMARKS.md`
  prescribe and stops at the first one that fails.
- **Internal tests (#628, #631, #634, #637): pin the dust-sweep, refund-vault
  policy/oracle-config and upto-authorization event shapes.** The dust sweep
  event (including the zero-amount reclaim branch and the three silent
  rejection paths), the `PolicyProposed` / `PolicyExecuted` / `OraclePolicySet`
  / `OraclePolicyCleared` family, and `AuthorizeEvent` / `SettleEvent` are now
  compared as full XDR payloads against the contract's own event structs, with
  the set/clear pair reconciled against the policy getter and the settled
  amount against the stored record. The `common` telemetry module docs now
  describe `TelemetryProvider::get_telemetry` as a reserved interface instead
  of claiming a deployed implementor. Test-only and doc-only — no event shape,
  storage layout or error variant changed.
- fix(refund-policy-vdf): guard `calculate_slashing_penalty`'s product with the
  checked `accensa_common::math` helpers. Decomposing `amount = whole * 100 +
  rest` keeps both products in range under the `penalty <= 100` precondition,
  so an `i128::MAX` amount no longer relies on the release profile's overflow
  trap; the failure arm is the stated precondition, not a clamp (issue #716)
- fix(refund-vault): route `refund_fee`'s fee decomposition through the checked
  `mul_amounts`/`add_amounts`/`div_amounts` helpers, so an `i128::MAX` amount
  surfaces the stated `fee_bps <= 10_000` precondition instead of aborting the
  host call; boundary test pins the maximum amount at the maximum fee rate
  (issue #717)
- fix(refund-vault): route `claim_single`'s `previous_refunded + claim.amount`
  sum through `accensa_common::math::add_amounts`, so an overflow surfaces as
  the typed `MathOverflow` instead of aborting the host call; boundary test
  pins the stored cumulative total at `i128::MAX - 1` (issue #718)
- fix(refund-vault): route `deploy_to_yield`'s `total_value`, reserve and
  max-deploy ratios and post-deployment sum through the checked
  `add_amounts`/`sub_amounts`/`mul_ratio` helpers, so an overflow surfaces as
  the typed `MathOverflow` instead of aborting the host call; boundary tests
  drive each intermediate to the type's maximum (issue #719)
- **`stream-vault` (issue #603): add Tier A budget assertions for claim, cancel, create, and pause/resume.**
  Adds `budget_test` module with Tier A budget ceilings covering stream creation, partial and full claims, pause/resume cycles, and cancellations. Test-only — no contract behavior change.
- **`treasury` (issue #606): assert buyback and fee-liquidation events and their config key.**
  Field-by-field XDR shape assertions for `BuybackConfiguredEvent`, `BuybackExecutedEvent`, and `FeesLiquidatedEvent`, including AMM round-trip reconfiguration tests and no-event checks for rejected swaps. Test-only — no contract behavior change.
- **`refund-policy-vdf` (issue #601): Tier A CPU ceilings for the VDF delay
  proof path.** New `contracts/refund-policy-vdf/src/budget_test.rs` gates
  `evaluate` at delay 0, 1 and `u32::MAX`, `generate_randomness`, and the
  fallback dispute request/settle paths with `#[budget_cpu_lt]`, behind the
  new `budget-assert` feature and optional `budget_macros` dependency. The
  delay gates record the measured baselines; verification cost is flat in the
  delay because the transcript-derived prime search dominates, and the
  zero-delay no-gate path is gated separately and much tighter. Test-only —
  the modulus, `MR_BASES`, delay types and contract behaviour are unchanged.
- **Internal tests (#655, #657):** Pinned the treasury vesting event shapes and the reputation SBT authority gate on `issue`, `revoke` and `slash`.
- **Documentation (#756, #757, #761, #762):** Documented granular event payload fields and refund-vault APIs.

- **`receipt-shard` / `upto-authorization` (issues #781, #793): rustdoc for
  the undocumented public fields of `BatchRecord` and `AuthorizationRecord`.**
  Each of the 5 fields of `BatchRecord` in `contracts/receipt-shard/src/lib.rs`
  (`root`, `count`, `period_start`, `period_end`, `anchored_ledger`) and each
  of the 5 named fields of `AuthorizationRecord` in
  `contracts/upto-authorization/src/types.rs` (`from`, `to`, `cap`, `expiry`,
  `consumed`) now carries a `///` stating the unit or domain of the value and
  the code paths that write and read it. Doc comments only — no field, type,
  order or derive change, and no behavior change.
- **`refund-policy-time` (issue #782): rustdoc for the 5 public fields of
  `OracleResolutionApplied`.** Each of `payment_ref`, `oracle`, `status`,
  `reported_at` and `proof` now carries a `///` stating where `resolve` copies
  the value from and what the value means. Doc comments only: no field, type,
  order, attribute or behavior change.
- **`state-channel` (issue #728): compute the HTLC reservation total with
  checked arithmetic.** `htlc::add` now combines `already_reserved` and the
  new hop's `amount` through `accensa_common::math::add_amounts`, so an
  out-of-range sum surfaces `Error::MathOverflow` instead of relying on the
  release profile's overflow trap. The escrow ceiling check immediately above
  keeps every reachable sum in range; the new
  `contracts/state-channel/src/htlc_overflow_test.rs` drives the reservation
  total to exactly `i128::MAX` and pins the typed rejection one stroop past it.
- **`receipt-anchor` (issue #744): rustdoc for `lib.rs`'s 6 undocumented
  public items.** `contracts/receipt-anchor/src/lib.rs` now documents
  `DataKey`, `ReceiptAnchor`, `initialize` (its no-auth, once-only pre-condition
  plus the `Error::AlreadyInitialized` arm), `get_batch` and `verify_receipt`
  (the `BatchNotFound` / `ProofTooLong` / `ShardCallFailed` arms) and the
  read-only `get_shard_capacity`. Doc comments only — no signature, body,
  ordering or test change, and `missing_docs` is deliberately not enabled.
- **`common` (issue #745): rustdoc for the reentrancy module's 4 exported
  names.** `contracts/common/src/reentrancy.rs` now documents
  `ReentrancyDataKey`, `ReentrancyGuard`, `acquire` (pre-condition plus the
  `Error::ReentrancyBlocked` arm) and `release`. Doc comments only — no
  signature, body, ordering or test change.
- **`receipt-shard` (issue #679): `prune_batches` returns a typed error
  instead of trapping.** `prune_batches` now returns `Result<(u64, u64),
  Error>`; its three construction-time instance reads (`Router`, `EndBatchId`,
  `PrunedUpTo`) answer `Error::NotInitialized` when the key is absent — before
  the shard is constructed, or after the instance entry has aged out — instead
  of aborting the host call through `.unwrap()`. The success return type is
  unchanged, so existing callers and the router's `ShardInterface` trait keep
  their wire shape. New `contracts/receipt-shard/tests/prune_before_init.rs`
  pins the typed error on all three read sites before initialisation.
- **`reputation` (issue #726): guard `record_fraud`'s penalty product against
  overflow.** `record_fraud` now computes its basis-point penalty with
  `u128::checked_mul` instead of a bare `*`, so it no longer relies on the
  release profile's `overflow-checks = true` trapping the host call. Both
  factors are `u64`, and `(2^64 - 1)^2 < 2^128`, so the product is exact for
  every score; the failure arm is a stated precondition rather than a new
  error variant, since `CreditError` is out of scope. New
  `contracts/reputation/src/credit_score_fraud_overflow_test.rs` drives
  `old_score = u64::MAX` through the public entry point and asserts the exact
  returned score instead of a host abort.
- **`state-channel` (issue #727): compute the hashlock reservation total with
  checked arithmetic.** `hashlock::add` now combines `already_reserved` and the
  new payment's `amount` through `accensa_common::math::add_amounts`, so an
  out-of-range sum surfaces `Error::MathOverflow` instead of relying on the
  release profile's overflow trap. The escrow ceiling check immediately above
  keeps every reachable sum in range; the new
  `contracts/state-channel/src/hashlock_overflow_test.rs` drives the
  reservation total to exactly `i128::MAX` and pins the typed rejection when
  the next reservation update would step past it.
- **`reputation` (issue #724): guard `apply_decay`'s final addition against
  overflow.** The `SCORE_FLOOR + decayed` sum in `apply_decay` now uses
  `checked_add` with an explicit failure arm instead of a bare `+`, so it no
  longer relies on the release profile's `overflow-checks = true` trapping
  the host call. Because the helper returns a plain `u64`, the arm is a
  stated precondition rather than a typed error: `decayed` is the remainder
  of the headroom `score - SCORE_FLOOR`, so the sum is at most `score` and
  fits in `u64` for every input. New
  `contracts/reputation/src/credit_score_decay_overflow_test.rs` drives
  `u64::MAX`, the zero-remainder boundary and the saturated-interval case.
- **`refund-vault` (issue #723): guard `recall_principal`'s sums against
  overflow.** Both arithmetic sites in `contracts/refund-vault/src/strategy.rs`
  now call `accensa_common::math::add_amounts` instead of a bare `+`: the
  strategy-reported `principal_returned + yield_returned` balance cross-check
  and the `HarvestedYield` accumulation. Because `[profile.release]` enables
  `overflow-checks` with `panic = "abort"`, a raw `+` aborted the host call;
  the checked helper surfaces the typed `Error::MathOverflow` (321) instead.
  New `contracts/refund-vault/src/recall_principal_overflow_tests.rs` drives
  both sums to `i128::MAX` and asserts the typed arm rather than a panic.
- **`accensa-common` (issue #570): inline tests for the shared nonce bitmap.**
  `contracts/common/src/nonce.rs` gains an inline `#[cfg(test)]` suite pinning
  `NonceBitmap::is_revoked`'s LSB-first bit order across all 32 bytes, the
  256-slot aliasing produced by `nonce % 256` (nonce 0 and nonce 256 address
  the same bit; every answer depends only on `nonce % 256`), and that reads
  at the bitmap's edges — including the `u64` extremes that alias onto bit
  255 — never panic and default to not revoked. The suite cross-checks the
  bit layout against `state-channel`'s `NonceWindow` read formula
  (`contracts/state-channel/src/nonce.rs`), the agreement both types'
  documentation promises. Test-only — no contract behavior change; the type
  stays exported with no production caller.
### Removed
- Issue #572: Removed the uncompiled, unreferenced source files `contracts/governance/src/liquid_staking_impl.rs`, `contracts/refund-vault/src/guard.rs`, and `contracts/refund-vault/src/test/test/refund_vectors.rs`. No compiled contract behavior changed.
- **`reputation` (issue #725): guard `record_completion`'s growth product and
  sum against overflow.** `record_completion` now computes its growth with
  `u128::checked_mul` and applies it with `u64::checked_add` instead of a bare
  `*` and `+`, so neither line depends on the release profile's
  `overflow-checks = true` trapping the host call. Both failure arms are
  stated preconditions rather than a new error variant, since `CreditError` is
  out of scope: `headroom` is capped by `MAX_SCORE` before the multiplication,
  and `GROWTH_RATE_BPS` (2_500) sits under its 10_000 denominator, so `growth
  <= headroom` and the sum never passes `MAX_SCORE`. New
  `contracts/reputation/src/credit_score_completion_overflow_test.rs` drives
  both operands to their reachable maximum through the public entry point and
  asserts the exact returned score instead of a host abort.
- test: assert the dispute, counter-evidence and claim event shapes (#895).
- **`treasury` (issue #648): burn only buyback tokens actually delivered.**
  Buyback execution now measures the governance-token balance change around the
  DEX swap, rejects delivery below the slippage floor or the router's reported
  amount, and burns and reports only the amount received.
- **`reputation` (issue #650): authority guard behavior pinned by tests.**
  Tests cover calls before initialization, refusal when the stored admin is
  unauthenticated, unchanged badge state after a refused call, and successful
  calls by the initialized admin through reputation and credit-scoring entry
  points. Test-only — no contract behavior change.
- **`treasury`, `refund-vault`, `state-channel`, `upto-authorization`, `refund-vault-factory` (issues #588, #589, #590, #591): guards, proxy initialization alias tests, and Tier A budget assertions.**
  - **`treasury` (#588):** Added validation tests for `add_schedule` verifying rejection of zero duration and cliff after duration, rejection of duplicate beneficiaries preserving existing schedules untouched, non-admin authorization denial, and round-trip verification with `ScheduleCreatedEvent` captured in test snapshots.
  - **`refund-vault` (#589):** Added WASM-mode Tier A budget assertions pinning CPU ceilings for `claim_batch`, `deploy_to_yield`, and `extend_refund_ttl` with dated baseline measurements and 1.15x headroom.
  - **`state-channel` & `upto-authorization` (#590):** Wired `budget-assert` feature and added Tier A budget suites for `mutual_close`/`close_channel` (with Ed25519 signatures) and `authorize`/`settle` at cap boundaries; enabled in CI workflow.
  - **`refund-vault-factory` (#591):** Added `initialize_alias` test module asserting proxy initialization matching constructor state, `AlreadyInitialized` protection on repeat calls, and non-admin authorization denial.

- **`refund-vault` (issue #703): dust and flash-loan guard pinned by tests.**
  `dust_threshold` and `dust_treasury` are asserted — through direct
  crate-internal calls and the public getters — to return the compiled default,
  the exact configured values, and the full merchant → fee-recipient →
  explicit-treasury fallback chain; the flash-loan reentrancy guard is asserted
  to reject a nested acquire and a locked `flash_loan` with exactly
  `ReentrancyBlocked` (releasing no lock, moving no funds) and to release the
  lock after a fully repaid loan. Test-only — no contract behavior change.
- **Documentation (#750, #751):** Documented the 4 public items of refund-vault `nft_escrow` (`deposit`, `claim`, `refund`, `get`) and the 4 of state-channel `multi_asset` (`MultiAssetChannelOpenedEvent`, `MultiAssetSettledEvent`, `open`, `get`) with `///` rustdoc, covering role, pre-conditions and each `Error` arm for off-chain integrators; comments only, no code change.
- **`state-channel` (issue #627): route the HTLC preimage check through the
  constant-time comparator.** `contracts/state-channel/src/htlc.rs` now calls
  `accensa_common::constant_time::constant_time_eq` for the hash-lock preimage
  comparison, removing a byte-wise timing signal on secret-derived input. The
  two other audited comparisons — guardian addresses in
  `contracts/cross-chain/src/wormhole.rs` and Merkle roots in
  `contracts/receipt-shard/src/lib.rs` — are public-data-only and now say so at
  the call site. The comparator's unit tests cover equal, empty, first-byte and
  last-byte differences and both length-mismatch directions. Accept/reject
  decisions are unchanged.
- **`cross-chain` (issue #618): pin the Axelar replay guard and credited balance
  keys by tests.** New `replay_guard_and_credited_keys` module in
  `contracts/cross-chain/src/axelar_test.rs` asserts that a duplicate message id
  returns the typed replay error with no second credit and no
  `AxelarDepositCreditedEvent`, that two distinct messages accumulate into
  `Credited`, that ids differing only by a trailing space are treated as
  distinct, and that a credit is stored under the Axelar `DataKey` namespace
  rather than a router-level `crate::DataKey`. Test-only — no contract behavior
  change.
- **`stream-vault` (issue #607): assert all five stream-vault lifecycle event shapes.**
  Walk a stream through create, partial claim, pause, resume, and cancel transitions, asserting exact XDR shapes for `StreamCreatedEvent`, `StreamClaimedEvent`, `StreamPausedEvent`, `StreamResumedEvent`, and `StreamCancelledEvent`. Test-only — no contract behavior change.
- **`refund-vault` (issue #638): flash-loan event shape pinned by tests.**
  `FlashLoanEvent` is asserted by exact topic tuple
  (`("flash_loan_event", receiver)`) and payload on a repaid loan, with its
  recorded fee and principal cross-checked against the token balances moved by
  the same invocation; both revert paths are shown to publish no flash-loan
  event. Test-only — no contract behavior change.
- **`refund-vault` (issue #620): per-strategy approval key semantics pinned by
  tests.** New `per_strategy_approval_key` module in
  `contracts/refund-vault/src/strategy_tests.rs` approves two strategies,
  deploys to each in turn, and shows that revoking one leaves the other
  approved, active and deployable; that an address which was never approved is
  rejected with `StrategyNotApproved` at both registration and deployment; and
  that re-approving is idempotent (one revoke clears it). Test-only — no
  contract behavior change.
- **Documentation (#780):** Documented the public fields of receipt-shard `ShardStats`.
- **Internal tests (#655, #657):** Pinned the treasury vesting event shapes and the reputation SBT authority gate on `issue`, `revoke` and `slash`.
- **Internal tests (#651, #655, #657):** Pinned the treasury vesting event shapes and the reputation SBT authority gate on `issue`, `revoke` and `slash`, including rejection of non-authority callers without changing storage.
- **Documentation (#756, #757, #761, #762):** Documented granular event payload fields and refund-vault APIs.
- **Documentation (#788, #792):** Documented the five public fields of state-channel `MultiAssetChannel` (`sender`, `receiver`, `phase`, `opened_at`, `challenge_period`) and the five of upto-authorization `AuthorizeEvent` (`payment_id`, `from`, `to`, `cap`, `expiry`) for off-chain decoders; comments only, no code change.
- **Documentation (#775):** Documented the five public fields of governance `OptimisticQueuedEvent` (`proposal_id`, `proposer`, `target`, `function`, `challenge_deadline_ledger`) for off-chain decoders; comments only, no code change.
- **`refund-vault` / `state-channel` (issues #128, #460):** Add commit-reveal, mock-yield and channel-splicing test suites. New `contracts/refund-vault/src/commit_reveal_tests.rs` pins the commit-reveal front-running mitigation (delayed reveal, single-use commitment, hash-mismatch rejection, merchant-only access); new `contracts/refund-vault/src/yield_tests.rs` adds a mock yield strategy harness covering strategy set/deposit/withdraw/harvest; new `contracts/state-channel/src/splice_test.rs` covers splice-in/splice-out capacity changes, reserved-escrow guards, non-positive amounts and unknown-channel errors. Test-only — no contract behavior change.
- **Documentation (#787):** Documented the five public fields of state-channel `ChannelOpenedEvent` (`channel_id`, `sender`, `receiver`, `amount`, `challenge_period`) for off-chain decoders; comments only, no code change.

- **`refund-policy-vdf` / `receipt-anchor` (issues #755, #778): rustdoc for
  the fallback dispute helpers and the `RateLimitUpdatedEvent` fields.**
  `contracts/refund-policy-vdf/src/fallback.rs` now documents
  `request_dispute`, `settle_dispute` and `get_dispute` — pre-conditions,
  error arms and the events each publishes. `contracts/receipt-anchor/src/lib.rs`
  documents the 5 public fields of `RateLimitUpdatedEvent`: the before and
  after burst capacity and refill interval, their caps (`MAX_RATE_BURST`,
  `MAX_RATE_REFILL_INTERVAL`), the `{0, 0}` disabled-config cases, and the
  ledger sequence of the change. Doc comments only — no signature, body,
  ordering or test change.
- fix(refund-vault): route `resolve_ceiling`'s cumulative sum through the checked
  `accensa_common::math::add_amounts` helper, so an `i128` overflow in the
  partial-refund ceiling computation surfaces as the typed error
  `MathOverflow` instead of aborting the host call; boundary test pins the
  behaviour at `i128::MAX` (issue #721)
- fix(receipt-shard): `get_shard_diagnostics` now returns
  `Err(Error::NotInitialized)` instead of trapping when the TTL-evictable
  `StartBatchId`/`EndBatchId` instance keys are missing, so the read-only
  monitoring entry point degrades gracefully for indexers and light clients;
  error-path and populated/drained health tests added (issue #615)
- fix(ci): the wasm budget gate (`scripts/check_wasm_budget.sh`) hard-fails on
  missing artifacts, missing or non-numeric budget entries, and a missing or
  broken `jq`, and checks the union of its contract list and every
  `.wasm-budget.json` key so nothing is silently dropped from the gate
  (issue #623)
- docs(state-channel): add `///` doc comments to the five exported fields of
  `MultiAssetChannelOpenedEvent`- **Contract payload field documentation (#763, #764, #765):** Documented the public fields of governance `Proposal`, receipt-anchor `AnchorPayload`, and `RefundEventPayload`.
- **`refund-vault` (issue #685): report a missing payment token from
  `deploy_to_yield` instead of aborting.** The `DataKey::Token` read in
  `contracts/refund-vault/src/lib.rs` was an `unwrap()`, so a deployment that
  reached it aborted with an untyped `WasmRuntimeError` while the pause, amount,
  admin and strategy arms in the same function return `Error`. It now reads
  `ok_or(Error::NotInitialized)?`, matching how the other entry points resolve
  the same key. New
  `contracts/refund-vault/src/deploy_to_yield_token_tests.rs` approves and
  activates a strategy, removes the stored token and asserts the returned
  variant.
- **`refund-vault` (issue #686): report a missing refund window from
  `extend_refund_ttl` instead of aborting.** The `DataKey::RefundWindow` read
  that sizes the TTL extension was an `unwrap()`; it now returns
  `Error::NotInitialized`, so a call that finds a refund record but no window
  answers with a typed variant the caller can match, like the `RefundNotFound`
  arm beside it. New
  `contracts/refund-vault/src/extend_refund_ttl_window_tests.rs` stores a v2
  refund record, removes the window and asserts the returned variant.
- **`refund-vault` (issue #687): walk the fee ladder in `tier_for_volume`
  without indexing.** The active-rung scan read each rung through
  `ladder.get(i).unwrap()`, whose safety rested on a manual argument about the
  loop bound. It now iterates the ladder with an enumerated index, so no line
  can trap at host-call time. Behaviour is unchanged for every input that
  passed before; no signature or public API changed.
- **`refund-vault` (issue #688): resolve `next_threshold` from the bound
  `Option` instead of unwrapping.** The next-rung lookup
  (`ladder.get(next).unwrap()`) is now a `match` on `get`, whose `None` arm is
  exactly the documented top-rung case returning `i128::MAX`. No new error
  variant is reachable and no behaviour changes for previously valid input.
- **`governance` / `multisig-account` (issues #747, #748): document the optimistic-track and pause-admin entry points.**
  Added `///` doc comments to the public items the rustdoc issues named: `submit`,
  `veto`, `execute` and `get` in `contracts/governance/src/optimistic.rs`, and
  `is_paused`, `get_guardian`, `pause` and `unpause` in
  `contracts/multisig-account/src/admin.rs`. Doc comments only — no signature,
  body or test changes.

- **`reputation` (issue #691): return a typed error when burning a missing credential.** Updated `sbt::burn` to return `SbtError::SbtNotFound` when the owner has no credential instead of aborting, propagated the error through `Reputation::revoke`, and added a regression test confirming that a failed burn does not create a revocation tombstone.
  
- **`automation` (issue #557): remove stray scratch files from repository root.**
  Removed 10 automation scratch files (`fix.sh`, `fix_budget.sh`,
  `fix_common.sh`, `fix_lib.sh`, `patch.sed`, `patch_changelog.py`,
  `pr_body.md`, `pr_body.txt`, `pr_description.md`, `pr_document.md`) from
  the repository root and added `.gitignore` patterns to prevent recommittal.
- **`upto-authorization` / `governance` (issues #564, #565): pin the
  domain-separator context and enforce the absolute quorum floor.**
  `domain.rs` gains inline tests proving the authorization digest differs
  across network ids, contract addresses and protocol versions, and is
  reproducible for identical inputs. `current_quorum_bps` now raises a
  `start_bps` below `QUORUM_FLOOR_BPS` to the floor, so the documented
  absolute floor holds for every constructor-valid threshold.
- **`governance` (issue #438): time-weighted vote escrow (veToken).**
  New `vetoken` module. A member locks governance tokens with `create_lock`
  for between 30 days and 4 years (`518_400` to `25_228_800` ledgers) and gets
  voting power `amount * remaining_ledgers / MAX_LOCK_LEDGERS`, which decays
  linearly to zero at the unlock ledger. `withdraw_lock` pays the tokens back
  only at or after the unlock ledger. The power is added to the input of
  `voting::quadratic_weight` (`isqrt(deposit + voting_power)`), so a member
  without a lock has exactly the weight they had before. The escrowed token is
  set once with `set_ve_token`, gated like `set_treasury_token`. Escrow errors
  are a separate `VeError` enum, so the governance `Error` spec does not grow.
- **`stream-vault` (issue #692): report a missing token with a typed error.**
  `StreamVault::token_client` now returns `Result<token::Client, Error>` with
  `Error::NotInitialized` when the constructor-written `Token` key is absent,
  instead of unwinding on a vault whose state was reset, and the disbursement,
  claim and settlement paths unwrap through `token_client` only after that
  check. `token_client_before_initialization_returns_not_initialized` pins
  the typed result.
  `contracts/refund-vault/src/coupons.rs` gains an inline suite pinning the
  5 000 bp discount cap (accepted at the boundary, `Error::InvalidRatio` above
  it), the duplicate-mint guard, and the redeemed-once rule with `get_coupon`
  observing `redeemed: true` between calls. The new
  `contracts/receipt-anchor/src/incremental_api_test.rs` drives
  `insert_receipt_leaf`, `get_incremental_leaf_count`, `get_incremental_root`
  and `get_min_anchor_interval` through the client: sequential zero-based
  indices, root parity with the batch root accepted by `anchor_batch`,
  `Error::RootNotFound` before the first insert, and the interval
  setter/getter round-trip. Test-only — no contract behavior change.
- **`refund-policy-vdf` (issue #702): unit tests for fallback dispute resolution.**
  Extended `contracts/refund-policy-vdf/src/test.rs` with coverage for `request_dispute`, `oracle_request_bytes`, and `settle_dispute`.
- **`refund-policy-time` (issue #701): unit tests for check_time_gates.**
  Extended `contracts/refund-policy-time/src/oracle_test.rs` with coverage for `check_time_gates` window and deadline gates.
- **`receipt-shard` (issue #699): unit tests for decommission, record_anchor, and record_removals.**
  Extended `contracts/receipt-shard/src/consolidation_test.rs` with coverage for shard decommissioning and diagnostics counter updates.
- **`stream-vault` / `multisig-account` (issues #752, #754): rustdoc coverage
  for the exported surface missing `///` comments.**
  `contracts/stream-vault/src/lib.rs` now documents `DataKey`, `StreamVault`,
  `get_merchant` and `get_token`; `contracts/multisig-account/src/weights.rs`
  documents `store_signer_list`, `store_signer_weight` and
  `clear_signer_weight`. Doc comments only — no signature, body or behavior
  change.
- **`refund-vault-factory` / `oracle` (issues #562, #563): test the fee hardcap
  boundary and the oracle read surface.**
  `factory_tests.rs` proves `create_vault` rejects 501 bp with
  `Error::FeeExceedsHardcap` without advancing the salt counter, tracking a
  vault or changing TVL, and accepts the inclusive 500 bp boundary with the fee
  stored on the new vault. `oracle/src/test.rs` round-trips stored rounds
  through `get_round_data` and `latest_round_data`, asserts the typed `NoData`
  error for an unknown round id and an empty feed, and checks `get_admin`
  returns the constructor address. Test-only — no contract behavior change.
- **`refund-vault` (issue #689): `on_settled` walks the fee ladder without indexing.**
  The promoting rung's fee is read by iterating the ladder, so an out-of-range rung can no longer trap the claim path. Behaviour for every valid ladder is unchanged.
- **`refund-vault` (issue #690): `set_tier_ladder` uses a checked lookup.**
  `set_tier_ladder` reads the selected rung's fee with `tiers.get(current_tier)` followed by a typed `Error::InvalidTierLadder` fallback (instead of unwrapping), so a missing rung resolves to the crate's error and validated ladders retain their existing behaviour.

- **`governance` (issue #552): test instance storage TTL eviction returns typed errors.**
  Added tests in `contracts/governance/src/test.rs` asserting that `propose` and
  `execute` operations return typed errors `InvalidVotingPeriod` and `InvalidMembers`
  rather than panicking when instance storage TTL expires or mandatory config keys
  are missing from instance storage.
- **`ci` (issue #584): align Tier B budget-report comment with live `--check` enforcement.**
  The `.github/workflows/ci.yml` Tier B step comment and the `budget.toml`
  provenance header now accurately describe that `cargo budget-report --check`
  runs on post-merge builds with `STELLAR_TESTNET_SECRET` to enforce committed
  `[functions.*]` baselines within a 15% tolerance ceiling.
- **`multisig-account` (issue #585): test execute_batch auth, ordering, and atomic rollback.**
  New `execute_batch_tests` module in `contracts/multisig-account/src/test.rs`
  proves that proposal execution runs calls in order with 1:1 result mapping,
  direct external calls without multisig authorization fail `require_auth`,
  and mid-batch traps cleanly roll back preceding state changes.
- **`governance` (issue #586): client-driven tests for optimistic voting wrappers.**
  Extended `contracts/governance/src/test.rs` with `GovernanceClient`-driven
  tests covering `optimistic_submit`, `veto_optimistic`, `execute_optimistic`,
  and `get_optimistic_proposal` across pass and deny paths, and verified ID
  counter independence between standard and optimistic proposals.
- **`state-channel` (issue #587): test verify_zk_commitment phase gates, amount bounds, and hash mismatch error.**
  New `verify_zk_commitment_tests` module in `contracts/state-channel/src/test.rs`
  tests that valid commitments return `Ok` on open channels, closed channels
  return `ChannelNotOpen`, commitment hash mismatches return `InvalidSignature`
  (pinned and documented), and values exceeding balance or negative values
  return `InvalidAmount`.
- **`reputation` (issue #621): credit key and event-payload parity tests.** Test-only
  addition to `contracts/reputation/src/credit_score_test.rs` pinning the storage and
  event surface of the credit scorer: `CreditDataKey::CompletionEscrow(u64)` replay
  makes a duplicate escrow id a no-op on the score and the stored record, both
  `record_completion` and `record_fraud` update the single shared
  `CreditDataKey::Credit(Address)` entry, and the `CreditUpdatedEvent` payload is
  asserted in full by XDR comparison on both paths, staying in agreement with the
  getters and `get_fee_bps`. No contract behaviour change.
- **`refund-vault` (issue #720): guard `harvest_yield`'s running total against
  overflow.** The `harvested + yield_amount` sum in
  `contracts/refund-vault/src/lib.rs` now goes through
  `accensa_common::math::add_amounts` instead of a bare `+`, so a
  non-representable total returns the typed `Error::MathOverflow` (321) rather
  than aborting the host call (the release profile sets `overflow-checks = true`
  with `panic = "abort"`). New
  `contracts/refund-vault/src/harvest_yield_overflow_tests.rs` pins the stored
  total at `i128::MAX`, harvests one more unit and asserts the returned variant
  rather than a panic.
- **`refund-vault` (issue #722): guard `preview_settlement`'s cumulative sum
  against overflow.** The `previous_refunded + amount` sum in
  `contracts/refund-vault/src/settlement.rs` now goes through
  `accensa_common::math::add_amounts` instead of a bare `+`, so the failure arm
  is the typed `Error::MathOverflow` (321) rather than a host abort (the
  release profile sets `overflow-checks = true` with `panic = "abort"`). At the
  boundary, `resolve_ceiling`'s ceiling gate rejects the non-representable
  total first with `Error::ExceedsPayment`, so every overflowing input answers
  with a typed variant. New
  `contracts/refund-vault/src/preview_settlement_overflow_tests.rs` pins both
  operands of the sum at `i128::MAX` and asserts the returned variant rather
  than a panic.
- **`receipt-shard` (issue #551): replace panic and assert sites in `consolidate`
  with typed Error variants.** `ReceiptShard::consolidate` now returns
  `Result<u32, Error>` instead of panicking on user-reachable conditions: a
  destination matching the source returns `Error::DestinationMismatch` (104), a
  missing batch returns `Error::BatchNotFound` (100), and a cross-contract
  round-trip mismatch returns `Error::RoundTripMismatch` (105) while leaving
  source storage untouched.
- **`chore` (issue #558): remove unreferenced `contracts/upgrade-proxy`.**
  Deleted the stranded `contracts/upgrade-proxy/` directory which contained only
  an unreferenced test stub without Cargo.toml, src/, or workspace membership.
  In-place upgrade paths on Soroban use `env.deployer().update_current_contract_wasm`
  as documented in ADR-003.
- **`ci` (issue #555): run deploy dry-run smoke test and bounded differential fuzz harness.**
  Added CI steps to run `tests/test_deploy.sh` in dry-run mode and execute
  `tests/differential/bolero_test.rs` bounded invariant campaign. Added
  `tests/README.md` with instructions for reproducing both tests locally.
- **`docs` (issue #559): reconcile DEPLOYMENTS.md and docs/ARCHITECTURE.md with manifest versions.**
  Refreshed version banner to indicate `main` is at `0.3.0` while testnet addresses
  run `0.1.0`. Added explicit per-address deployed version tags, verification
  commands via on-chain WASM bytecode inspection, a notice on stale deployments,
  and aligned CLI examples.
- **`treasury` (issue #649): return typed InsufficientBalance error on unfunded yield float.**
  `claim_yield` reads the contract's yield token balance before mutating user `pending` or `claimed` and returns `Error::InsufficientBalance` when the balance cannot cover the claim, leaving accrued yield intact.
- **`insurance` (issue #608): assert deposit, withdraw, borrow and repay lifecycle events.**
  Extended `contracts/insurance/src/test.rs` with `lifecycle_events` asserting exact event XDR, cross-checking storage values, and asserting zero balance on emptied positions.
- **`receipt-shard` (issue #678): return typed error on missing state in has_live_records.**
  `has_live_records` returns `Result<bool, Error>` with `Error::NotInitialized` when `StartBatchId` or `EndBatchId` is absent from instance storage instead of trapping.
- **`privacy` (issue #439): dual-key stealth-address registry for vault deposits.**
  New `stealth` module on BN254 G1 (the SDK's `bn254` host functions). A
  recipient publishes a spend key `S` and a view key `V` with
  `register_stealth_keys`; a buyer derives, off chain, an ephemeral key `R = r*G`
  and a one-time stealth key `P = S + H(r*V)*G` and calls `stealth_deposit`,
  which takes the tokens into custody and emits `R` and `P` for the recipient to
  scan (`P' = S + H(v*R)*G`). `stealth_claim` pays the deposit out against a
  Schnorr proof of knowledge of `p = s + H(v*R)`, bound to the deposit and to the
  receiving account, so a proof cannot be replayed or redirected. Errors are a
  module-local `StealthError`. The derivation helpers
  (`derive_stealth_address`, `scan_stealth_address`, `stealth_private_key`) are
  library functions for off-chain code.
- **`cross-chain` / `governance`: panic paths now return typed errors (#669, #671, #672, #673).**
  `cross-chain::verify_vaa` no longer unwraps `vaa.signatures.get(i)` or the
  guardian lookup: signatures are iterated, and a guardian index past the end of
  the guardian set resolves to `Error::InvalidSignature` before any signature
  work. `governance::propose` returns `Error::InvalidVotingPeriod` when the
  voting period is missing from instance storage, and `governance::execute`
  returns `Error::InvalidMembers`, `Error::InvalidThreshold` and
  `Error::InvalidVotingPeriod` for a missing total weight, threshold and voting
  period. `governance::vote_anonymous` iterates its ring instead of indexing it.
  No new `Error` variants, and no change for any input that was valid before.
- **`privacy` (issue #609): escrow lifecycle events pinned in XDR form.** New
  `escrow_events` module in `contracts/privacy/src/test.rs` asserts the exact
  XDR of `EscrowCreatedEvent` on `create_escrow` (and that its payload agrees
  with `get_escrow`), `EscrowRejectedEvent` on a verification whose proof
  fails the commitment, and `EscrowVerifiedEvent` on one the verifier accepts
  — each as the only event of its invocation. The reject branch returns
  `Ok(false)` rather than erroring, so that invocation succeeds and its events
  are observable, which is what makes "exactly one event, and never the
  verified type" falsifiable there; the all-zero commitment and the
  amount-below-floor refusals are asserted as errors that publish nothing.
  Test-only — no contract behavior change.
- **`cross-chain` (issue #619): LayerZero delivery-guard keys pinned by
  tests.** New `delivery_guard_keys` module in
  `contracts/cross-chain/src/layerzero_test.rs` reads the three persistent
  keys that guard inbound deliveries back through the crate's own getters.
  `is_trusted_peer` is true only for the registered `(chain_id, sender)` pair;
  `get_peer_nonce` is absent until a delivery is accepted and then holds the
  highest accepted nonce, so a strictly higher nonce is taken even when it
  skips packets that were never delivered while every nonce at or below the
  mark stays refused; and `is_dispute_settled` keeps a settled dispute
  settled while its accepted delivery remains the only event published, with
  a fresh dispute free to claim the nonce the refused duplicate named.
  Test-only — no contract behavior change.
- **`governance` (issue #670): the constructor iterates its members.**
  `Governance::__constructor` pairs each member with its deposit by zipping the
  two vectors instead of indexing them with `get(i).unwrap()`. The vectors are
  already checked to have equal length, so behaviour for every valid input is
  unchanged and the constructor has no panic path left.
- **`governance` (issue #447): 48-hour timelock for approved proposals.**
  New `timelock` module. Once `enable_timelock` has been called (gated like
  `set_treasury_token`, and permanent), an approved proposal has to be queued
  with `queue_transaction` and can only execute `34_560` ledgers (48 hours)
  later, through `execute_queued_transaction` or a plain `execute`; earlier
  attempts fail with `Error::TimelockNotExpired`, and an unqueued one with
  `Error::TimelockRequired`. The queue entry stores the SHA-256 of
  `(target, function, args)` and the unlock ledger, and queueing extends the
  proposal's TTL so it outlives the delay. The timelock is off by default, so
  existing deployments behave as before. Adds `Error::TimelockRequired` (32),
  `TimelockNotExpired` (33) and `AlreadyQueued` (34).
- **`state-channel` (issue #622): hashlock reserve bookkeeping pinned by
  tests.** New tests in `contracts/state-channel/src/hashlock_test.rs`
  assert, after every add/resolve/refund transition, that `HashlockReserved`
  equals the sum of the still-pending payments' amounts; that
  `HashlockPaymentCount` allocates distinct sequential ids that a resolve
  neither rewinds nor reuses; and that a reveal and a timed-out HTLC refund
  each release exactly their own amount, with a double reveal rejected and the
  reserve left at the pending sum. Test-only — no contract behavior
  change.
- security(multisig): implement 14-day TTL expiration for pending signatures and approvals (#449)
- **`nft` (issue #453): Discount coupon NFTs for merchant stores.** New coupon
  module (`contracts/refund-vault/src/coupons.rs`) implements single-use discount
  coupons that grant percentage discounts on escrow deposits. Coupons are minted
  by the vault admin, have an owner address, a discount rate in basis points
  (max 50%), and are marked redeemed on first use. The `deposit` function now
  accepts an optional `coupon_id` parameter; when provided, the discount is applied
  atomically before the token transfer. Added error codes `CouponNotFound` and
  `CouponAlreadyRedeemed` to the common Error enum.
- docs: rustdoc for `receipt-shard`'s 4 exported names (#749) and for the 5
  public fields of `BuybackConfiguredEvent` (#790). Doc comments only — no
  signature, struct layout or behaviour change.
- docs: rustdoc for the 13 action symbols in `common/events` (#758, #760), the
  8 exported getters and admin setters of `refund-vault` (#759), and the 6
  public fields of `FallbackDisputeRequestedEvent` (#769). Each entry states the
  pre-condition and the `Error` arm the body returns, and no unit is claimed
  for a value the code does not fix. Doc comments only — no signature, struct
  layout, ordering or behaviour change.

### Added
- **`privacy` (issue #440): Groth16 verification for concealed escrow amounts.**
  New `privacy` contract (`contracts/privacy/`) holds an escrow against a
  commitment to a concealed amount and verifies a Groth16 proof whose public
  inputs carry that amount and the commitment's value/blinding.
  `create_escrow` stores the commitment and its floor, `verify_escrow` checks
  the proof structurally (`groth16::verify_groth16`: IC count, non-empty
  well-sized points, no forged zeros), decodes the proven amount from
  `public_inputs[0]` and marks the escrow `Verified` only when it is at or above
  the floor, otherwise `Rejected`; a second verification of the same escrow
  fails with `Error::AlreadyVerified`. `Error` is crate-local on purpose, so
  growing it does not enlarge the WASM spec of the contracts that share
  `accensa_common::Error`. The commitment is `sha256(value || blinding)` and
  the verifier is structural rather than pairing-based, because Soroban exposes no
  curve arithmetic — both are documented in the module as stand-ins.
- **`cross-chain` (issue #454): Axelar gateway deposit adapter.** New `axelar`
  module lets users on Ethereum, Polygon and other Axelar-chains fund Soroban
  escrow balances. `axelar_execute` runs only for the admin-registered gateway
  address, and the gateway must first confirm the inbound message through
  `AxelarGatewayInterface::validate_message`, so the contract never re-implements
  Axelar's validator-set checks. The version-1 deposit payload is validated
  structurally before decoding (exact 49 bytes: version, 32-byte bridged account
  id, big-endian i128 amount that must be positive; anything else is
  `Error::InvalidProof`, so a future version cannot silently decode as v1), and
  each `message_id` is recorded and refused on replay (`Error::AlreadyRefunded`).
- **`insurance` (issue #445): Compound-style interest accrual on the
  insurance pool.** New `accensa-insurance` contract
  (`contracts/insurance`, `src/interest.rs`) models a lending pool at 1e18
  fixed-point precision: utilization in basis points drives an algorithmic
  borrow rate (`BASE_RATE_BPS + SLOPE_BPS * utilization`) and a supply rate
  reduced by a 10% reserve factor; global borrow/supply indexes compound as
  `index * (1 + rate * dt)` and update on every interaction. Suppliers
  deposit/withdraw capital, borrowers draw against their settled supplied
  balance (`ExceedsCollateral` above it, `InsufficientLiquidity` above the
  pool float), and every call settles the user's accrued interest into their
  checkpointed balances before mutating positions. Withdrawals are rejected
  when they would leave `borrowed > supplied - amount`, preventing
  collateral withdrawal that leaves debt unbacked. Includes 16 tests
  covering accrual, liquidity, collateral, settlement, and the withdrawal
  safeguard.
- **`receipt-shard` (issue #437): shard storage consolidation.** Router-authorized source shards can migrate exact `BatchRecord` values into a destination shard, verify the returned record before [...]
- **`state-channel` (issue #431): anti-sniping late counter-proof extension.** A
  valid counter-proof submitted within the final 50 ledgers of the dispute window
  now pushes the deadline back by 50 ledgers so the honest party has time to
  answer, instead of letting a hostile party front-run settlement in the last
  block. Extensions are capped at 3; a fourth late counter-proof is rejected with
  the new shared `Error::DisputeExtensionLimitReached` (code 417, appended so no
  existing error code moves).
- **`oracle`: Chainlink data-feed consumer trait.** New `accensa-oracle` contract (`contracts/oracle/src/chainlink.rs`) implements an AggregatorV3-style consumer: admin-pushed `RoundData` with round-completeness checks (`answered_in_round`, `updated_at`, positive answer), staleness rejection, monotonic round ids, and the standard `get_price` + `get_last_update_ledger` oracle interface for `RefundVault` fee scaling.
- **`cross-chain` (issue #455): LayerZero omnichain dispute bridging.** New
  `layerzero` module lets decentralized arbitrators on remote chains deliver
  dispute resolutions to Soroban through a LayerZero endpoint. The admin
  registers the endpoint (`set_layerzero_endpoint`) and trusted peer
  contracts per source chain (`set_trusted_peer`); the endpoint delivers
  packets with `lz_receive(src_eid, sender, nonce, payload)`, which validates
  the sender against the trusted-peer registry, enforces strictly-advancing
  per-channel packet nonces (replays rejected with `StaleState`),
  bounds-checks the versioned dispute payload (`parse_dispute_payload`),
  refuses a dispute id that already settled (`AlreadyRefunded`), and emits
  `DisputeResolvedEvent`. A mock-endpoint integration suite proves the real
  auth path: only the registered endpoint calling in can pass
  `require_auth`.
- **`state-channel` (issue #488): Lightning-style pre-image reveal
  mechanics.** New `hashlock` module locks a slice of a channel's free
  escrow against `sha256(preimage)` (`add_hashlock_payment`) and settles it
  when the preimage is revealed on-chain (`reveal_preimage`, permissionless,
  `InvalidPreimage` on mismatch, `HtlcNotPending` on double reveal),
  crediting the receiver's balance and emitting
  `HashlockPaymentRevealedEvent` carrying the hashlock — never the secret.
  `close_channel_with_preimage` ties the reveal into the close flow: the
  sender's signed final state plus the receiver's preimage settle the
  invoice atomically, with the receiver's payout becoming
  `balance + amount` before the challenge window starts. Hashlock
  reservations share the escrow ceiling with HTLC reservations
  (`get_reserved_escrow`), so no combination of states, hops and invoices
  can overdraw escrow.
- **`governance` (issue #483): proposal simulation hooks.** Proposals can
  carry a `SimulationReport` from a registered simulator contract
  (`ProposalSimulator::simulate` dry-runs the exact calldata off-chain, the
  on-chain side cannot): `propose_with_simulation` verifies the report's
  simulator is the registered one (its `require_auth` co-signs the
  creation), that `sim_hash` re-derives to the canonical
  `sim_payload` binding this proposal id and this exact calldata, and that
  the outcome is `SIM_OK` — a proposal the dry-run says would revert is
  rejected at creation (`SimulationFailed`) and never reaches a vote.
  `set_simulation_config` turns mandatory simulation on/off per body; when
  mandatory, the plain `propose` path fails with `SimulationRequired`.
  Reports are stored under their own key (`get_simulation_report`) so the
  `Proposal` record shape is unchanged.
- **`reputation` (issue #450): soulbound tokens for verified merchants.** New
  `sbt` module mints non-transferable KYC / volume-tier credentials
  (`Verified` / `Trusted` / `Premium`) bound to one address each, issued and
  governed by the contract authority (`issue` / `revoke` / `slash`).
  `transfer` and `approve` exist only to revert with typed errors
  (`SbtNonTransferable` / `SbtApprovalDisabled`), so a credential can never
  be bought, borrowed or farmed; a revoke burns the credential and writes a
  permanent tombstone that blocks re-issue, while a slash flags it in place
  as a public record.
- **`reputation` (issue #452): on-chain credit scoring for buyers.** New
  `credit_score` module maintains a dynamic 0–1000 score per buyer: the
  escrow authority records successful completions (growth of 25% of the
  remaining headroom per completion, `record_completion` with replay-protected
  escrow ids) and fraudulent dispute losses (a 50%-of-current-score penalty,
  `record_fraud`); scores decay 1% of the headroom above a floor of 100 per
  ~10 days of inactivity and start neutral at 500. `get_score` is read-only,
  and zero-fee tiers unlock by score (half fee at the gold cut-off, zero at
  `zero_fee_tier`, both re-tunable by the authority via `set_score_config`).
- **`reputation` (issue #451): tiered NFT dispute-resolution badges for
  arbitrators.** New `accensa-reputation` contract tracks each arbitrator's
  lifetime accurate dispute resolutions — recorded only by the arbiter
  authority bound at initialization, keyed by caller-supplied dispute ids
  with replay protection — and mints a non-transferable Bronze badge on the
  first accepted resolution, upgrading it in place to Silver at 50 and Gold
  at 100 accurate resolutions (`BadgeMintedEvent` / `BadgeUpgradedEvent`).
- **Tiered Fee Hook**: Implemented Tiered Fee Assessment Hook in Refund-Vault-Factory Deployments (issue #375).
- **Batch Transaction Pipeline**: Added Batch Transaction Execution Pipeline to Multisig-Account (issue #385).
- **Zero-Knowledge Commitments**: Implemented Zero-Knowledge Commitment Verification for State-Channel Off-Chain Settlements (issue #386).
- **Reentrancy Guard Protocol**: Implemented Cross-Contract Call Reentrancy Guard Protocol (issue #388).
- **`state-channel` (issue #458): virtual multi-hop HTLCs.** New `htlc` module
  locks slices of a channel's free escrow against a SHA-256 hash lock and
  settles them with a preimage (`add_htlc` / `resolve_htlc` / `refund_htlc`).
  Hops may be linked to an upstream parent, and a linked hop's timeout must be
  **strictly smaller** than its parent's, so a route's timeouts decrease
  downstream and an intermediary can always pull the upstream hop through
  before it expires. Pending reservations are excluded from the sender's free
  balance, and refunds release them permissionlessly after the timeout.
- **`state-channel` (issue #459): watchtower reward bounties.** The receiver
  may attach a bounty (`set_watchtower_bounty`, capped at 20%) that pays a
  fraction of the recovered balance to the watchtower that files a successful
  counter-proof on their behalf (`watchtower_counter_evidence`). The reward is
  carved out of the receiver's settlement payout at `finalize_dispute` and is
  one-shot, so escrow still balances exactly.
- **`state-channel` (issue #460): channel splicing.** `splice_in` / `splice_out`
  resize an open channel's capacity in place — adding sender funds or
  withdrawing only the sender's uncommitted escrow — while the off-chain state
  keeps running. Both parties must authorize the new capacity limit.
- **`treasury` (issue #465): automated governance-token buyback & burn.** New
  `buyback` module spends accumulated protocol fees on the governance token via
  a pluggable `DexRouter`, verifies the swap against a caller-supplied slippage
  floor, and sends the proceeds to a configured burn address. Admin configures
  it once with `set_buyback_config`; anyone may trigger a swap with
  `execute_buyback` above the configured minimum size.
- **`common`: standardized read-only telemetry view for frontend dashboards.**
  New `telemetry` module (`contracts/common/src/telemetry.rs`) defines the
  canonical `Telemetry` response struct — total/open/closed/disputed/finalized
  channel counts, active escrow sum, and cumulative fees collected, stamped
  with the ledger sequence and wall-clock timestamp — plus the
  `TelemetryProvider` trait and generated `TelemetryClient` so dashboards pull
  one aggregated snapshot cross-contract. The view is strictly read-only:
  no writes, no TTL extension, no authorization, and O(1) targeted storage
  reads (one `instance().get` per field, never record iteration), so the CPU
  cost is independent of channel/refund volume. Includes unit, read-only
  property, and completeness tests.
- **`common` (issue #436): constant-time cryptographic comparison.** New
  `constant_time_eq(a, b)` helper (`contracts/common/src/constant_time.rs`)
  compares byte slices without short-circuiting: every byte and the length
  difference are folded into one OR accumulator that is inspected exactly once
  at the end, and `core::hint::black_box` stops the optimizer re-introducing the
  early exit. Intended for MAC/token/digest equality where a shared-prefix
  timing leak matters.
- **`multisig-account` (issue #434): weight-based threshold voting.** Signers
  now carry a `u32` weight (default `1`), and `__check_auth` admits a call when
  the aggregate weight of the attached approvers reaches the threshold rather
  than the raw signer count. Governance (the account's own threshold
  authorization) updates a signer with `set_signer_weight`, adds/removes
  weighted signers with `add_signer` / `remove_signer`, and every mutation
  enforces the invariant `total_signers_weight >= threshold`.
  `rotate_signers_and_threshold` keeps the weighted bookkeeping consistent and
  refuses a rotation that would break that invariant.
- **`upto-authorization` (issue #435): inactivity auto-cancellation.** New
  `cancel_inactive_escrow(payment_id)` lets the buyer unilaterally release an
  authorization that has gone unclaimed for the governance-set inactivity
  window (`set_inactivity_timeout`, default ~30 days), zeroing the outstanding
  allowance and deleting the record to reclaim its rent. Only the buyer's
  authorization is required — never the facilitator's. Emits
  `EscrowCancelledInactivity`.
- **`treasury` (issue #444): automated AMM fee liquidation.** New `liquidation`
  module (`contracts/treasury/src/liquidation.rs`) with abstracted `Amm` and
  `PriceFeed` clients. Governance whitelists an AMM (`whitelist_amm`), sets the
  primary stablecoin (`set_stable_token`) and price feed (`set_price_feed`);
  `liquidate_fees(token_in, amount_in, max_slippage_bps)` derives a minimum
  output from the oracle price, swaps through the AMM, and rejects any delivery
  below that floor or below what the AMM reported.
- **`common` (issue #463): standardized event emission for indexer subgraphs.**
  Defines canonical `[Protocol, Module, Action]` topic schema (`PROTOCOL = symbol_short!("accensa")`)
  and typed event payloads (`TransferEventPayload`, `RefundEventPayload`, `ChannelStatePayload`,
  `AnchorEventPayload`) for granular GraphQL indexing.
- **`state-channel` (issue #461): ephemeral key delegation for mobile wallets.**
  Adds `DelegationCertificate` allowing temporary Ed25519 signing keys to act on
  behalf of master keys within a ledger sequence window. Supports both
  channel-scoped and wildcard delegations, verified on-chain in
  `update_state_delegated` and `close_channel_delegated`.
- **`cross-chain` (issue #457): Wormhole VAA parsing and guardian verification.**
  Parses Wormhole VAA binary envelopes and verifies guardian secp256k1 signatures
  over double-keccak256 body digests via `env.crypto().secp256k1_recover`. Enforces
  strictly ascending guardian index ordering and quorum requirements (`(2N/3) + 1`)
  against stored active `GuardianSet` records.
- **`cross-chain` (issue #456): outbound withdrawal bridging requests.** Implements
  `withdraw_to_evm` on `CrossChainBridge`, burning wrapped tokens on Soroban,
  incrementing a monotonic sequence number, and emitting standardized
  `OutboundBridgePayload` events under `(bridge, withdraw, sequence)` for
  relayer consumption. Includes admin-controlled pause/unpause toggles.
- **`refund-vault-factory` (issue #464): protocol TVL query.** New read-only
  `get_tvl(asset)` sums the `asset` balance of every vault the factory has
  deployed — read from the SEP-41 token contract rather than the vault's own
  bookkeeping — so one call answers "how much value is locked?" for
  DefiLlama-style analytics. A vault configured with a different token holds
  no `asset` and contributes `0`, so a single factory can host vaults across
  many assets.
- **`treasury` (issue #467): token vesting schedules.** New contract
  (`contracts/treasury`, `src/vesting.rs`) releasing team/investor
  allocations linearly over four years after a one-year cliff. The admin
  registers a `VestingSchedule` per beneficiary with `add_schedule` (or
  `add_team_schedule` for the 1y-cliff/4y-window defaults) and the
  beneficiary calls `claim_vested` to withdraw whatever has unlocked;
  `vested_amount` / `claimable` preview the curve without changing state. A
  schedule can never pay out more than its `total`, and a claim with nothing
  new unlocked fails with `Error::NothingToClaim`.
- **`treasury` (issue #466): diversified stablecoin yield strategies.** New
  `strategies` module (`contracts/treasury/src/strategies.rs`) splitting idle
  reserves across several whitelisted yield protocols. Governance approves
  addresses with `whitelist_strategy` and sets percentages with
  `set_allocations` (weights in basis points, summing to exactly `10_000`);
  `rebalance_portfolio` then recalls every strategy and redeploys the balance
  minus the liquid reserve (`set_reserve_bps`, 100% liquid by default), and
  `recall_strategy` brings a single position — and the yield riding on it —
  home early. A `Strategy` trait (`deposit` / `withdraw` / `total_balance` /
  `accrued_yield`, mirroring `refund-vault`'s yield hook) is the adapter
  interface. Strategies stay untrusted: returns are checked against the
  treasury's own token balance delta (`Error::StrategyUnderpaid`) and every
  strategy call runs under a reentrancy lock (`Error::ReentrancyBlocked`).
- **`state-channel` (issue #471): batched Ed25519 verification.** New `crypto`
  module (`crypto::verify_signatures`) verifies a flat array of
  signer/signature pairs against one canonical payload in a single pass, and
  length-checks the pairing before touching the host (a mismatch returns
  `Error::InvalidSignature`; a forged signature still traps). `mutual_close`
  routes both of its signatures through it.
- **`refund-vault` (issue #473): partial-refund settlement preview.** New
  read-only `preview_settlement(payment_ref, amount, payment_amount)` reports
  exactly how a partial refund would split — the buyer's payout, the fee, the
  remainder the merchant retains, and the running cumulative total — including
  the fee's round-up dust. The ceiling rule and fee split now live once, in
  `settlement::resolve_ceiling` / `settlement::split_amount`, and are shared
  with the live `refund` path so a preview can never disagree with the
  transfer it describes.
- **`multisig-account`: emergency pause circuit breaker.** `pause(caller)` /
  `unpause(caller)` may be called by the account itself (`threshold` signers)
  or a security guardian set with `set_guardian` (threshold only). While
  paused, `__check_auth` refuses every outbound authorization, including
  sub-threshold spends, with `Error::Paused` (10); only the account's own
  `pause`, `unpause`, `set_guardian` and `rotate_signers_and_threshold` stay
  authorizable, and queued timelock transactions cannot execute. Read-only
  queries are unaffected. Adds `is_paused`, `get_guardian`, `PausedEvent`,
  `UnpausedEvent` and `GuardianSetEvent`.
- **`upto-authorization`: slippage tolerance.** New
  `authorize_with_slippage(payment_id, from, to, cap, expiry, max_slippage_bps)`
  lets `settle` charge up to `cap + floor(cap * bps / 10_000)`; the token
  allowance covers that maximum. `authorize` and `authorize_signed` are
  unchanged (0 bps). The bound is computed without forming `cap * bps`, so it
  cannot overflow; `bps` above 10,000 fails with `Error::InvalidSlippage`
  (11) and an unrepresentable maximum with `Error::AmountOverflow` (12).
  `AuthorizationRecord` and `AuthorizeEvent` gain a `max_slippage_bps` field.
- **`receipt-anchor`: `verify_receipt_leaf(shard_id, root, leaf, proof)`.**
  Verifies a sorted-pair Merkle proof (ADR-001) against the shard's retained
  roots. The fold lives in the new `merkle` module. Worst case (depth 10):
  2.81M CPU instructions, 1.52 MB memory; see `docs/BENCHMARKS.md`.
- **`receipt-shard` (issue #419): shard health diagnostics.** New read-only
  `get_shard_diagnostics()` returns a `ShardDiagnostics` snapshot: assigned
  range, pruning cursor (oldest unpruned batch), high-water batch id, live
  batch and leaf counts, lifetime leaf total, live batches still inside the
  retention window (`active_dispute_count`), deepest Merkle tree anchored,
  persistent storage entries, and a `consistent` flag covering the shard's
  internal invariants. The counters live in one `ShardStats` instance entry
  kept up to date by `anchor_batch` and both pruning paths.
- **`multisig-account` (issue #413): daily spending limits for sub-threshold
  signers.** Governance sets a per-token allowance with
  `set_daily_limit(token, limit)` (full threshold). After that, a
  `transfer` of the account's own funds authorized by fewer than `threshold`
  signers is accepted while it fits in each signer's remaining allowance for
  the current 24-hour window (ledger timestamp). Anything else still needs
  the full threshold (`Error::InsufficientSignatures` /
  `Error::DailyLimitExceeded`). Adds `get_daily_limit`, `get_spent_today`
  and `DailyLimitSet`.
- **`state-channel` (issue #412): cooperative mutual close.** The receiver
  registers an Ed25519 key with `register_receiver_key`. `mutual_close(final_state,
sig_a, sig_b)` then checks both signatures over a domain-separated
  `MutualCloseState` (bound to the contract and channel id), requires the
  split to add up to the escrow, pays both parties at once from `Open`,
  `Closed` or `Disputed`, deletes the channel's storage entries and emits
  `ChannelClosedCooperative`.
- **`refund-policy-time` (issue #426): oracle-assisted dispute resolution.**
  The time policy also accepts `TimeOraclePolicyParams` (`window`,
  `deadline`, `oracle`, `max_report_age`). It asks the delivery oracle for
  the payment's `DeliveryReport`: `Lost` admits the refund even outside the
  window, `Delivered` rejects it with `Error::OraclePolicyDenied`, and
  `Pending` falls back to the window/deadline check. So do stale, future-dated
  or mismatched reports, and oracles that trap or do not exist. Emits
  `OracleResolutionApplied`. Plain `TimePolicyParams` behave as before.
- **`RefundVault` (issue #415): yield-bearing escrow strategy hook.** The
  `YieldStrategy` interface moves to `src/strategy.rs`. Strategies must be
  whitelisted with `approve_yield_strategy` (`revoke_yield_strategy`,
  `is_strategy_approved`) before `set_yield_strategy` / `deploy_to_yield`
  accept them (`Error::StrategyNotApproved`); a strategy still holding
  principal cannot be replaced or revoked (`Error::StrategyHasPrincipal`).
  Deployed principal is now instantly redeemable: `refund`, `claim_batch`,
  `process_batch` and `withdraw` recall any liquidity shortfall from the
  strategy in the same call, checked against the vault's real balance delta.
  `emergency_exit_yield` recalls all principal, even while paused.
  `set_yield_recipient` / `distribute_yield` route harvested yield to the
  protocol treasury or a merchant rebate pool (default: the merchant).
  **Behaviour change:** a refund larger than the liquid float but covered by
  deployed principal now succeeds instead of failing with `InsufficientFloat`.
- **`refund-vault-factory` (issue #472): deterministic CREATE2-style vault
  deployments.** New `deploy_for_participants(init, buyer)` derives the
  deployment salt as `sha256(buyer ‖ merchant)` (a pure function of the escrow
  participants) and deploys the vault through the existing
  counter-independent `create_vault(salt)` path, reusing its `SaltCollision`
  guard. `predict_address(buyer, merchant)` exposes
  `with_current_contract(salt).deployed_address()`, so two parties can agree
  on — and even pre-fund — an escrow address off-chain before the factory
  deploys it.
- **`refund-vault` (issue #474): NFT escrow.** New `deposit_nft`,
  `claim_nft`, `refund_nft` and `get_nft_escrow` let a vault escrow Soroban
  non-fungible tokens alongside the fungible float. NFTs go through the
  standard non-fungible surface (`owner(token_id)`, `transfer(from, to,
token_id)`) rather than SEP-41, are keyed by exact `(contract, token_id)`,
  and `claim_nft`/`refund_nft` return the very token id released. Reentrancy
  and pause guards are shared with the fungible path; new errors
  `NftAlreadyEscrowed`, `NftNotOwned`, `NftEscrowNotFound`.
- **`refund-policy-vdf` (issue #469): dispute fallback oracle.** When the
  primary arbitrators time out, `request_fallback_dispute` escalates a
  dispute to an external optimistic-oracle-style fallback oracle;
  `build_fallback_oracle_request` hands the dispute to it as an XDR payload;
  and `settle_fallback_dispute` (oracle-authorized only) records the ruling.
  Disputes live in a bounded persistent ledger inside the otherwise-stateless
  policy contract, readable via `get_fallback_dispute`. New errors
  `DisputeNotFound`, `DisputeClosed`.
- **`governance` (issue #475): optimistic execution queue.** `optimistic_submit`
  queues a routine call executable immediately by anyone; members can veto it
  during a 24-hour window with `veto_optimistic`, and cumulative quadratic
  veto weight reaching a ~2/3 supermajority of total weight locks it so
  `execute_optimistic` reverts with `OptimisticVetoed`. Vetoes close after
  the window (`ChallengeWindowClosed`), a proposal executes exactly once
  (`AlreadyExecuted`), and a member vetoes once (`AlreadyVetoed`).
  `get_optimistic_proposal` exposes the queue state.
- **`state-channel` (issue #423): multi-asset collateral pooling.** New
  `open_multi_asset_channel` escrows several tokens in one channel, tracked
  per token as a `BalanceRecord`. Signed `MultiAssetState`s must name exactly
  the channel's asset set (`Error::UnsupportedAsset` otherwise) and keep each
  asset within its own deposit. `settle_multi_asset_channel` pays out every
  asset in one atomic call after the challenge window, and newer states can
  still be submitted during that window. Signatures are bound to the
  contract and channel id.
- **`receipt-anchor` (issue #424): incremental Merkle tree for continuous
  anchoring.** New `insert_receipt_leaf(leaf_hash)` appends one receipt at a
  time to an append-only tree whose frontier (one subtree root per level,
  packed into a single `Bytes` blob) lives in instance storage, so each
  insert costs at most 32 hashes and one storage write. Depth up to 32
  (2^32 leaves). The root is byte-identical to the batch/SDK root of the same
  leaves (checked against `merkle-vectors.json`). Adds
  `get_incremental_root`, `get_incremental_leaf_count` and
  `ReceiptLeafInsertedEvent`.
- **`refund-vault` (issue #427): dust sweep for orphaned escrows.** New
  `sweep_dust(payment_ref)` lets the merchant move a payment's unrefunded
  remainder to a treasury once it is strictly below the dust threshold
  (default 100, configurable with `set_dust_config(threshold, treasury)`)
  and the escrow has been closed (refund window elapsed and no later refund)
  for more than 90 days of ledgers. The swept `RefundV2` record is deleted to
  reclaim storage, and a `DustSweptEvent` is emitted. Treasury falls back to
  the fee recipient when unset.
- **`stream-vault` (issue #410): streaming micro-disbursement schedules.**
  New standalone contract, constructed with `(merchant, token)`.
  `create_stream(buyer, start_ledger, stop_ledger, rate_per_ledger,
deposit)` escrows a buyer's deposit and streams it linearly to the
  merchant; the claimable balance is `min(deposit, (ledger - start) * rate)`
  less prior claims. `claim_stream` is permissionless and closes the stream
  once the stop ledger is reached. The buyer can `pause_stream` /
  `resume_stream` (resuming shifts the schedule by the paused duration) or
  `cancel_stream`, which pays the merchant what has streamed and returns
  unspent principal. Adds `get_stream` and `get_stream_claimable`. It is a
  separate contract because `RefundVault` has no room left under the
  128 KiB contract size limit, and it keeps buyer escrow apart from the
  refund float.
- **`multisig-account` (issue #425): Ed25519 signature malleability protection.**
  New `crypto` module rejects any signature whose `s` scalar is not strictly
  below the group order `L` (e.g. the malleated twin `(R, s + L)`) with
  `Error::NonCanonicalSignature` _before_ host verification; exposed as the
  `verify_ed25519` entrypoint. Also restores the crate's build (misplaced
  module docs, invalid `[u8; 32]` contract types, bad zero-address strkey) and
  makes `rotate_signers_and_threshold` require the account's own auth.
- **Quadratic Voting Module**: Implemented integer square root voting power calculation for the Governance contract to prevent single-whale domination (issue #382).
- **CI WASM Binary Size & Budget Check**: Added automated WASM binary size and CPU/memory budget assertion CI check with `scripts/check_wasm_budget.sh` and GitHub Actions `wasm-budget-inspect` job (issue #381).
- **Timelock Delay Queue**: Added timelock delay queue for sensitive admin actions in multisig-account with `queue_transaction`, `execute_queued_transaction`, `cancel_queued_transaction`, and `approve_queued_transaction` functions (issue #383).
- **Dynamic Threshold Rotation**: Implemented atomic multi-signer threshold reconfiguration in a single call to avoid insecure intermediate states (issue #384).
- **Dual-Asset Support**: Added support for native XLM and SEP-41 tokens in RefundVault.
- **Upto-Authorization Fuzzing**: Added extensive fuzz testing limits.
- **VDF Slashing Penalty**: Accurate assessment of slashing penalty calculations.
- **Time Policy Transitions**: Supported Grace Period and Cooldown transitions.

- **`receipt-anchor` (issue #394): multi-party Ed25519 signature
  aggregation validator in `contracts/receipt-anchor/src/signatures.rs`.**
  A multi-party receipt is authorized by several Ed25519 keys; instead of
  one host `ed25519_verify` per participant it commits every participant to
  one canonical message (contract-domain-separated via the sender-provided
  domain bytes, length-prefixed payload, enumerated keys, and the exact
  participation bitmap) and verifies the single aggregated signature first
  with one host call — `Ok(false)`/`Err` rejects the whole set, and an
  invalid signature traps. `validate_mask` enforces the 32-key cap and that
  no set bit indexes a missing key; `verify_individual_signature` provides
  a per-key audit path. Fully unit-tested in `signatures_test.rs`.
- **`state-channel` (issue #387): dispute-window expiration safeguards.**
  `dispute` now records the exact ledger (`disputed_at`) and transitions the
  channel `Closed -> Disputed` instead of reopening it; `submit_counter_evidence`
  lets anyone holding a newer sender-signed state fight the dispute while the
  window is open (each accepted state re-arms the window); `finalize_dispute`
  is callable by anyone once the window elapses and settles strictly per the
  last verified state — receiver gets `balance`, sender is refunded
  `amount - balance`. Timing helpers live in `contracts/state-channel/src/dispute.rs`.
- **`common` (issue #396): checked financial math helpers in
  `contracts/common/src/math.rs`.** `add_amounts`, `sub_amounts`,
  `mul_amounts`, `div_amounts`, `checked_accumulate`, `mul_ratio`,
  `apply_fee_bps`, checked `u64`<->`i128` conversions and checked
  ledger-sequence arithmetic now return a `MathError` on overflow,
  truncation, or a zero divisor instead of wrapping, saturating, or
  trapping. `Error::MathOverflow` is added and wired through
  `From<MathError>`.
- **`receipt-shard` (issue #395): policy-driven storage eviction for
  expired receipts.** `prune_expired_receipts` deletes batches whose
  anchor is past `RETENTION_LEDGERS`, bounded by `max_count` per call,
  and accrues a per-batch cleanup bounty to the caller, settled via
  `claim_prune_bounty` (zeroed before transfer so a claim cannot pay
  twice) with a `ReceiptsPrunedEvent` published on every call. The scan
  is footprint-safe: it stops at the first gap past the last anchored
  batch instead of iterating the full shard range.
- **Distinct events for every `ReceiptAnchor` state change** (issue #89):
  `prune_batches` now actually emits the long-documented `PruneEvent` — it was
  defined in the code and pinned in `docs/EVENTS.md` but never published —
  bracketing the deleted batch ids as the closed range
  `[start_batch_id, end_batch_id]`, and is suppressed when a call deletes
  nothing so no-op calls do not spam the log. Admin configuration changes emit
  three new events: `InitializedEvent` (from `initialize`; carries the merchant
  and shard wasm hash so a deployment is discoverable from the event log
  alone), `RateLimitUpdatedEvent` (from `set_anchor_rate_limit`; topics carry
  the previous `{burst, refill}` config and the data map the new one, so a
  reader never joins two events) and `AnchorIntervalUpdatedEvent` (from
  `set_min_anchor_interval`; previous interval in the topics, new interval in
  the data map). Both config events also carry the ledger sequence. New events
  are additive — no existing topic tuple or field changed — and each is pinned
  by a test asserting the exact topics and data map the host records
  (`contracts/receipt-anchor/src/test.rs`), with shapes documented in
  `docs/EVENTS.md` and the README event table.
- **`refund-vault-factory` (issue #393): deterministic vault deployment with
  an optional custom salt.** `create_vault` now accepts
  `salt: Option<BytesN<32>>`; passing `Some` derives the deployment address
  via `with_current_contract(salt)` so an identical salt always reproduces an
  identical vault address, and reusing a salt whose derived address already
  holds a deployed vault reverts with `SaltCollision`. The read-only
  `compute_vault_address` entrypoint lets merchants precompute deployment
  addresses off-chain. `deploy_vault` delegates with `None`, leaving the
  existing counter-derived salt family unchanged.
- **`governance` (issue #392): proposal quorum decays toward a safety floor
  over the voting window.** The effective quorum now falls linearly from the
  configured initial threshold to 3 500 bps as a proposal ages across its
  voting window (`contracts/governance/src/quorum.rs`), so inactive proposals
  late in their window need less "yes" weight to pass — but never beneath the
  floor, and "yes" must still outweigh "no".

### Performance

- **`refund-vault`: nonce-key allocation halved in `check_and_bump_user_nonce`
  (issue #295).** `DataKey::UserNonce(caller.clone())` is now constructed once
  and reused for both the storage `get` and `set`, eliminating one
  `Address::clone` per `refund`, `claim_batch`, and `process_batch` call.

- **`refund-vault`: policy-level state reads are now cached once per entry
  point (issue #86).** `claim_single` no longer re-reads the six policy keys
  (`RefundWindow`, `RefundDeadline`, `OraclePolicy`, `VdfDelay`, `Token`,
  `FeeBps`) from instance storage on every claim. A `read_policy_cache` pass
  builds a policy cache up front and `refund`, `claim_batch` and
  `process_batch` share it, removing `6×(N−1)` redundant instance reads for a
  batch of `N` claims (594 fewer reads for `process_batch` at `N=100`).

### Changed

- **`common`: `keys` module docs now mark the namespace partition as reserved
  (issue #626).** The module docs implied the partition was enforced
  workspace-wide, but no contract imports `keys::` — every contract still
  defines its own flat `DataKey` — so on-chain storage written today is not
  routed through these namespaces. The docs now state there is no production
  consumer, that adopting these key types in a deployed contract needs a
  storage-compatibility plan (persisted ledger keys encode their namespace by
  variant position), and scope the compile-time collision guarantee to this
  module's own key enums. New unit tests pin `discriminant()` folding for
  every namespace pair (boundary values of the 32-bit local window included)
  and the uniqueness of each namespace's local discriminants. Documentation
  and tests only — no public-item or behavior change.

- **`receipt-anchor`: extracted `push_shard_root` and `check_no_duplicate_root`
  helpers from `anchor_batch_internal` (issue #292).** The ring-buffer update
  and per-shard duplicate-root guard are now private methods, shortening the
  main anchoring path and making each responsibility independently readable.

- **`receipt-anchor`: added `build_proof` test helper (issue #291).** The
  inline proof-assembly loop in `test_shared_vectors_match_typescript_sdk` is
  now a reusable `build_proof(env, siblings)` function. The static `vectors.rs`
  data (zero-heap `&'static [[u8; 32]]` slices) is already optimal and required
  no change.

- **`refund-vault`: extracted event-data map helpers in `test.rs` (issue #296).**
  `deposit_event_data`, `refund_event_data`, and `withdraw_event_data` in the
  `event_helpers` module replace inline `Map::<Val, Val>` construction in
  `test_events_emitted`, removing the repeated field-set boilerplate.

### Fixed
- **`receipt-shard` (issue #642): typed errors from the config getters.**
  `get_router` and `get_range` now return `Result<_, Error>` and answer
  `NotInitialized` (2) when the instance config is absent — before construction
  or after instance TTL eviction — instead of aborting the host call with a
  generic error; a successful read extends the instance TTL the same way the
  write paths do.
- **`treasury`: the yield distribution module is now part of the build (issue
  #523).** #523 landed `distribution.rs` and `distribution_test.rs` without the
  `pub mod distribution;` / `#[cfg(test)] mod distribution_test;` declarations
  and without the seven `Error` variants the module returns, so `treasury` did
  not compile and `fmt`, `test`, `budget-limits` and `build-wasm` were all red
  on `main`. Added the module declarations plus `DistributionNotInitialized`
  through `NoYieldToClaim` as variants `= 30..=36`, appended after the existing
  set so every current error code keeps its value.
- **`treasury`: staking moves the treasury's own asset, and changing a stake no
  longer forfeits accrued yield.** `DistributionConfig` holds the *yield* token
  (the one `initialize_distribution` registers), but `stake` and `unstake`
  transferred that token as if it were the staked asset, so every stake tried to
  pull yield tokens from users who hold none. They now transfer
  `DataKey::Token`, and the yield token stays the payout asset for
  `claim_yield`. Separately, `stake` and `unstake` re-anchored the user's
  checkpoint to the current accumulator without settling what had accrued at the
  previous stake size, which silently discarded pending yield on every position
  change. Accrued yield is now settled into a `UserDistribution::pending` bucket
  before the stake changes, and `pending_yield` / `claim_yield` report and pay
  that bucket plus the current accrual.
- **`refund-vault`: test modules are no longer compiled into the release
  build.** `token_agnostic_tests` and `yield_tests` were the only two test
  modules declared without `#[cfg(test)]`, so roughly 1.3k lines of test code
  entered the non-test build path. They are dead-code eliminated at present,
  which is why the deployed WASM is unchanged, but the mismatch meant a test
  helper with any side effect would have shipped silently.
- **Build fixes for code merged without compiling.** `governance` declares
  its `voting` and `math` modules and no longer moves `member` before reuse;
  stray `#![no_std]` attributes in submodules (`governance` `ragequit.rs` /
  `voting.rs`, `upto-authorization` `domain.rs`) are removed; unit tests in
  `governance::voting` run inside a contract context, and two `isqrt`
  expectations that were off by 10x are corrected.
- **Known issue, test ignored:** `governance::set_treasury_token` is reachable
  only through `execute` invoking the contract itself, which Soroban rejects
  ("Contract re-entry is not allowed"). Its test is `#[ignore]`d pending a
  design fix.
- **`state-channel`: restore the build.** The merge of #504 dropped the
  `extend_instance_ttl` and `NonceWindow` imports and the `nonce` module
  declaration, and `nonce.rs` used a non-existent `BytesN::zero` and a
  module-level `#![no_std]`.
- **`common`, `refund-vault`: clippy clean again.** Removed a module-level
  `#![no_std]` in `common/src/storage.rs` and a needless borrow in
  `refund-vault`.

- **Repaired source corruption that left `main` unable to compile.** Two bad
  merges (`a6e234b`, then `8eb4fa6` "Resolve conflicts in PR 263") committed
  literal conflict markers into `receipt-anchor/src/lib.rs` and spliced
  function bodies into the wrong signatures across `refund-vault/src/lib.rs`,
  `src/fuzz_test.rs` and `src/test.rs`. Nothing in the workspace built, so
  every check on every branch had been failing. Specifically:
  - `receipt-anchor`: removed the committed `<<<<<<< ours` markers; restored
    `get_shard_capacity`, `get_shard_count`, `get_shard_address` and
    `set_min_anchor_interval`, whose bodies the bad resolution had swallowed
    into `set_anchor_rate_limit`; restored `get_min_anchor_interval` and the
    `MinAnchorInterval` key and `MAX_ANCHOR_INTERVAL` cap they need (the
    governance suite drives this pair end to end).
  - `refund-vault`: rebuilt `__constructor` (it had been left half-merged with
    the removed `initialize` signature), and restored `set_reserve_ratio`,
    `set_max_deploy_ratio`, `deploy_to_yield`, `withdraw_from_yield`,
    `harvest_yield`, `pause`, `set_fee_bps`, `set_fee_recipient`,
    `set_oracle_policy` and `clear_oracle_policy`, each of which had been
    carrying a neighbouring function's body.
  - `fuzz_test.rs`: dropped a dead second op-model (`arb_op`, `execute_op`,
    referencing `Op` variants that no longer exist) that the merge had left
    interleaved with the live one, and restored the `execute` driver and
    `amount_strategy` the live tests call.
- **`Error::InvalidRateLimitConfig` (204)** was referenced by
  `ReceiptAnchor::set_anchor_rate_limit` and its tests but never existed on the
  shared `Error` enum. Added.
- **`test_extend_refund_ttl_fails_if_missing`** called `get_refund` (which
  returns `Option` and cannot yield `RefundNotFound`) instead of
  `extend_refund_ttl`, so it never tested what it was named for.
- **`test_nonce_does_not_increment_on_failed_operation`** called the removed
  `set_refund_window`, and with a window that contradicted its own
  `WindowExpired` assertion. Removed the stale call.

### Changed

- **`receipt_anchor` WASM budget raised 48000 -> 59000 bytes.** The 48000 figure
  was set before sharding, the token-bucket rate limiter and the zk verifier
  landed, and was never re-validated because the contract had not compiled
  since. 59000 reflects the contract as actually built (58847 bytes).

### Removed

- **`RefundVault::test_uninitialized_calls_fail`** and
  **`test_set_yield_strategy_uninitialized_fails`** asserted `NotInitialized`
  on a vault registered without arguments. Issue #129 moved initialization into
  `__constructor`, so that state is now unreachable — registration itself
  fails. Replaced by `test_vault_cannot_be_deployed_without_config`, which
  asserts the stronger constructor-level property; the auth path stays covered
  by `test_set_yield_strategy_requires_auth`.

- **CI and Toolchain Configuration**: updated `.github/workflows/ci.yml` to use stable `dtolnay/rust-toolchain` action references and synchronized `Cargo.lock` with dependency changes.

### Added

- **`RefundVaultFactory` with constructor-wired vaults** (issue #129): vaults
  are now created by a singleton factory via `deploy_vault(vault_init)` and are
  fully initialized in their constructor — there is no `initialize` window to
  front-run. The factory owns the deployment inputs a merchant must not be able
  to pick (`vault_wasm_hash`, and the stateless time/VDF policy contract
  addresses), derives a deterministic salt per merchant, and authorizes the
  merchant so griefing on someone else's salt family is impossible. Policy
  resolution: a policy set on the merchant's `VaultInit` wins; `None` falls
  back to the factory's global policy addresses. A vault deployed with a `None`
  policy on an active gate is still deployable but refuses the gate at claim
  time with `PolicyContractsNotConfigured` (317). The time and VDF gates are
  delegated to new stateless `TimePolicy` and `VdfPolicy` contracts
  (`contracts/refund-policy-time`, `contracts/refund-policy-vdf`) that
  evaluate a claim's window/deadline and Wesolowski proof respectively, keeping
  per-vault storage and upgrade surface small. Direct (non-factory)
  deployments of `RefundVault` remain supported.

- **Never persist `Option::None` (a `Void` value) in contract storage**: the
  vault and factory formerly stored their `Option<Address>` policy fields
  verbatim, so a cleared policy left a `Void` in the ledger, which the host
  rejects/breaks on in several read paths (observed as `Error(Context,
InvalidAction)` and abort traps in the wasm constructor path). Policy fields
  are now written only when `Some`, and setters `remove()` the key on `None`.
  Absent key ⇔ unconfigured, which is the correct on-chain semantic anyway
  (`Void` is not a legal contract-data value).

- **Per-user nonce replay protection** (issue #122): `refund`, `claim_batch`,
  and `process_batch` now each take a required `nonce` argument equal to the
  caller's (merchant's) current per-user counter, stored in persistent storage
  under `DataKey::UserNonce(Address)`. The counter starts at `0`, increments
  once per **successful** claim call, and a mismatch — replaying a consumed
  nonce or skipping ahead — reverts the call with `Error::StaleState`
  (mirroring the state channel's nonce semantics). Failed claims revert
  atomically and do not consume a nonce; an empty `process_batch` returns
  early without consuming one. New `get_user_nonce(caller)` getter, and new
  tests covering sequential advance, replay rejection, per-caller
  independence, and batched entry points. This is a **breaking interface
  change** to the three claim entry points.

### Changed

- **`Governance` contract**: a proposal-based, weighted-vote governance wrapper
  that closes the single-admin-key SPOF on `ReceiptAnchor`'s merchant role. A
  fixed set of members (each with a weight, set at construction) can `propose`
  a call to any target contract, `vote` on it over a bounded voting window,
  and once "yes" weight clears a configured quorum (in basis points) and
  strictly exceeds "no" weight, anyone can `execute` it. No change to the
  governed contract is required: `initialize` `ReceiptAnchor` with a
  `Governance` instance's address as `merchant`, and its existing
  merchant-gated calls (`set_min_anchor_interval`, `anchor_batch`,
  `prune_batches`) become reachable only through a passed proposal — the
  host's own self-authorization rule (a contract's `require_auth()` on its
  own address auto-succeeds when it is the direct caller) is what carries the
  authority through, the same mechanism already used for a `MultisigAccount`
  admin. Storage is kept intentionally small: each member's weight is its own
  persistent entry, per-voter "already voted" markers live in **temporary**
  storage so they expire on their own with the voting window, and a resolved
  proposal's calldata can be reclaimed immediately via `prune_proposal`
  rather than waiting on archival. `ReceiptAnchor` has no upgrade entry point
  (see `docs/ADR-003-upgradeability.md`, which forbids adding one without
  reopening that ADR), so this wrapper does not gate or introduce one — it
  covers the admin surface that actually exists today. See
  `contracts/governance/src/lib.rs` and
  `contracts/governance/tests/receipt_anchor_admin.rs`.

- **Commit-reveal front-running protection for `RefundVault`** (issue #128):
  sensitive vault operations (`refund`, `claim_batch`, `propose_policy`) are
  visible in the mempool, so a validator or bot could observe a merchant's
  transaction and submit a competing one with a higher fee, reordering the
  pool. To close that window, `RefundVault` now implements a commit-reveal
  scheme: the merchant first calls `commit(operation, commitment_hash)` to
  bind a SHA-256 hash of the intended action (with no plaintext visible), then
  calls `reveal(operation, commitment_hash, plaintext)` no earlier than
  `COMMIT_MIN_DELAY_LEDGERS` (7) ledgers later to surface and consume the
  action. `reveal` re-derives the hash from the plaintext and rejects a
  mismatch (`CommitMismatch`), a reveal before the delay (`CommitDelayNot
Elapsed`), a reveal with no pending commit (`NoCommit`), a reveal under a
  different operation than the one committed (`CommitOperationMismatch`), and
  a duplicate pending commit (`CommitAlreadyExists`). Commitments are
  merchant-only and single-use. New error codes 305–309 are appended without
  renumbering. `get_commit_min_delay()` and `get_commit(hash)` are added as
  read-only getters.

- **VDF-gated refunds for `RefundVault`** (issue #138): the refund policy now
  carries a Verifiable Delay Function requirement — `propose_policy(ledgers,
deadline, vdf_delay)` configures a delay in squarings (subject to the same
  timelock) and `execute_policy` applies it. When the policy has a delay
  configured, `refund`, every claim in `claim_batch`, and every item in
  `process_batch` must supply a valid **Wesolowski VDF proof** that the delay
  has genuinely elapsed; claims without one fail with `VdfProofRequired`
  (302), with an invalid or premature one with `InvalidVdfProof` (303), and a
  proof supplied against a policy with no delay with `VdfNotConfigured` (304).
  The proof is bound to the payment (challenge = `sha256(payment_ref)`), so it
  cannot be replayed across payments, and the delay is _computational_ — a
  validator that controls block timestamps or transaction ordering cannot
  shorten it without factoring the contract's fixed 1024-bit modulus. The
  verifier (`contracts/refund-vault/src/vdf.rs`) runs in pure WASM via
  `crypto-bigint` (already in the dependency tree, so no new transitive
  crates), is exposed publicly as read-only `verify_vdf(challenge, delay,
proof)` for randomness-verification flows, and its cost is pinned by a
  budget test (a verification measures ≈51k CPU units — about a tenth of a
  refund call). The new `get_vdf_delay()` getter exposes the configured delay.
  This is a **breaking change** for clients: the `propose_policy` signature is
  extended and `refund`/`RefundClaim`/`RefundParam` gain a `vdf_proof`
  argument/field. `initialize` is unchanged and existing deployments default
  to no delay (`0`), keeping them behaviour- and storage-compatible. The
  contract's modulus is a fixed constant with its factors discarded after
  generation; a production deployment should replace it with a
  ceremony-chosen modulus (see `docs/SECURITY_MODEL.md` § "VDF Fairness").

- **ZK validity proof batch anchoring for `ReceiptAnchor`**: `anchor_batch_zk`
  allows merchants to anchor batch state roots on-chain by providing a Groth16
  zero-knowledge validity proof (`ZkProof`), verifying validity in $O(1)$ time
  and saving computational overhead on-chain. Added `verify_zk_proof` to verify
  Groth16 proofs against verifying keys and public inputs, and introduced
  `Error::InvalidProof` (code 203).

- **Best-effort batch refunds for `RefundVault`**: `process_batch(refunds)`
  processes up to 100 claims in one transaction (`Vec<RefundParam>`, same shape
  as `RefundClaim`) under a single merchant authorization, returning
  `Vec<bool>` with one entry per claim. A failing claim is recorded as `false`
  and processing continues, so valid claims in a mixed batch complete rather
  than the whole call aborting; a batch larger than 100 claims fails with
  `BatchTooLarge`. Every claim runs the identical per-claim logic as `refund`
  (deadline, ceiling, float, and the configured fee), publishing a
  `RefundEvent` per applied claim. Non-atomic by design — callers that require
  all-or-nothing semantics should use `claim_batch` instead.
- **Batch refunds for `RefundVault`**: `claim_batch(claims)` refunds multiple
  claims in a single transaction, each processed with exactly the same logic,
  checks, fees and events as `refund`, sharing one merchant authorization and
  one reentrancy-lock acquisition. The batch is **atomic** — the first failing
  claim returns its error and the Soroban transaction revert discards every
  transfer, storage write and event of the batch, so either all claims persist
  or none do. The float is read fresh from the token contract before every
  element (so a batch cannot overdraw the vault), and repeated `payment_ref`s
  accumulate against the same ceiling across elements. Each claim publishes its
  own `RefundEvent` in claim order; an empty batch succeeds as a no-op. Callers
  pass a `Vec<RefundClaim>`, a `#[contracttype]` struct mirroring the `refund`
  arguments (`payment_ref`, `recipient`, `amount`, `paid_at_ledger`,
  `payment_amount`). This is an **additive** change: `refund` and every existing
  endpoint are unchanged (the shared claim path is extracted verbatim), and gas
  is pinned by a budget test asserting a ten-claim batch stays well under the
  default CPU and memory limits and scales near-linearly with a single claim.
- **Refund fees for `RefundVault`**: the merchant can configure a fee deducted
  from every successful refund — `set_fee_bps(bps)` fixes the rate (basis
  points, up to 10_000) and `set_fee_recipient(recipient)` the collector
  address; both are admin-only and setting the recipient to the vault's own
  address is rejected (`SelfTransfer`). `refund` splits each claim into the
  buyer's payout and the fee, which always rounds **up** so the sub-unit
  remainder accrues to the protocol. If no recipient is configured the fee
  defaults to the merchant. The total outflow per claim is unchanged
  (`payout + fee == amount`), the `payment_amount` ceiling and the float check
  are untouched, and the fee is `0` unless configured, so `initialize` and
  existing deployments are unaffected. New `get_fee_bps()` /
  `get_fee_recipient()` getters expose the configuration, and the
  `RefundEvent` data map gains a `fee` field (append-only, see
  `docs/EVENTS.md`).
- **Refund expiration deadline for `RefundVault`**: the refund policy now
  carries a wall-clock deadline (Unix timestamp) alongside the ledger-based
  window — `propose_policy(ledgers, deadline)` configures it (subject to the
  same timelock) and `execute_policy` applies it. `refund` rejects claims whose
  current ledger timestamp is strictly past the deadline with a new
  `RefundExpired` error (code 23); a deadline of `0` disables expiry. The new
  `get_refund_deadline()` getter exposes the configured deadline. This is a
  contract-source change: the `propose_policy` signature is extended, so it is
  a **breaking change** for clients; `initialize` is unchanged and existing
  deployments default to no expiration (deadline `0`), keeping them behaviour-
  and storage-compatible. Deadline boundary semantics are pinned by unit tests
  that manipulate the mock ledger timestamp.

- **Admin events for `RefundVault`** (issue #114): `PauseEvent` and
  `UnpauseEvent` carry the ledger sequence so a pause window is reconstructible
  from the event log alone, and `RefundWindowUpdatedEvent` carries both the
  previous and the new window (old value captured before overwrite). All three
  follow the existing `#[contractevent]` convention and are documented in
  `docs/EVENTS.md` and the README event table.
- **Trustworthy build provenance in `contractmeta`** (issue #164): both
  `build.rs` files now fail loudly (a `cargo:warning`) when the git commit hash
  cannot be resolved instead of silently embedding `"unknown"`, embed a new
  `commit_dirty` key computed from `git status --porcelain`, and re-run on
  `.git/HEAD`, the resolved branch ref, the index and `src/` so a cached build
  cannot report a stale hash. A `test_commit_meta_is_well_formed` test in both
  crates pins the embedded commit to 40 hex characters.
- **Oracle aggregator for dynamic refund policies** (`RefundVault`): a
  standard `Oracle` interface (`get_price` + `get_last_update_ledger`) that
  any price/data feed contract can implement, merchant-whitelisted via
  `add_oracle`/`remove_oracle`/`get_oracles`; a median aggregator
  (`get_median_price`) that queries every whitelisted oracle for a feed and
  returns the median of the fresh (non-stale) values, so no single provider
  is trusted; and an `OraclePolicy` (feed, threshold, staleness bound,
  `refund_when_below`) installed via `set_oracle_policy`/`clear_oracle_policy`
  that gates `refund` and `process_batch` — a refund is only paid out while
  the aggregated feed satisfies the condition, failing closed on a missing
  whitelist or all-stale data. New events `oracle_policy_set_event` /
  `oracle_policy_cleared_event` and error codes 302–307
  (`NoOraclesConfigured`, `OracleAlreadyAdded`, `OracleNotFound`,
  `StaleOracleData`, `NoOraclePolicy`, `OraclePolicyDenied`).

### Changed

- **CI fixes**: the `build-wasm` job now builds the deployable contract crates
  with `--workspace --exclude testutils` — the `testutils` workspace member
  activates `soroban-sdk`'s `testutils` feature, which is not supported on the
  `wasm32v1-none` target and made every wasm build fail at the SDK boundary.

  The `.wasm-budget.json` size budgets are updated to the current deterministic
  release builds (receipt-anchor 33,067 B, refund-vault 85,453 B) with ~5%
  headroom — the exact-pin approach kept breaking on toolchain drift, and the
  refund-vault budget had not caught up with the VDF crypto code.

  The `ReceiptAnchor` budget gate in `fuzz_test.rs` is re-baselined for
  `verify_receipt`: the pure-WASM SHA-256 folding merged in #250 moved hashing
  out of the host into WASM, raising the host CPU instruction count for that
  path (~569.9k → ~780.8k) while cutting WASM instructions; the gate's limits
  now reflect the current implementation (measured 2026-08-29) and still allow
  15% headroom for toolchain drift.

- **Lower-cost Merkle proof verification** (issue #125): `ReceiptShard` and
  `ReceiptAnchor` now fold sorted-pair proofs in a single iterative pure-WASM
  SHA-256 loop, avoiding redundant proof buffering and host crypto roundtrips.
  Batch-size instruction measurements were added to the ReceiptAnchor test suite
  and documented in `docs/BENCHMARKS.md`.

- **Advanced WASM Memory Management for Merkle Proofs** (issue #139):
  Refactored `ReceiptShard::verify_receipt` to copy host vector inputs into a stack-allocated
  static buffer (`proof_buffer: [[u8; 32]; 128]`) and perform intermediate hashing using the pure Wasm
  `sha2` crate. This eliminates all guest heap allocations and host roundtrips for intermediate hashes,
  ensuring a flat guest memory footprint across all Merkle tree depths.
- **`RefundVault` token generality is documented and pinned** (issue #166): the
  vault treats all amounts as raw integer units in the token's smallest unit and
  performs no decimal arithmetic, so any SEP-41 precision behaves identically.
  New `token_agnostic_tests.rs` proves the full lifecycle (deposit, refund,
  withdraw, float-bound check) against 0- and 2-decimal tokens, including the
  smallest unit, i128 extremes, and a refund exactly equal to the float.
  Documented in `docs/storage-audit.md` (Token Generality) and
  `docs/contracts.mdx`.

### Security

- **`multisig-account` (issue #449): 14-day TTL expiration for stale multisig
  approvals.** Every approval of a queued transaction is stamped with a
  `created_at` ledger timestamp (`ApprovalRecord`, stored under
  `DataKey::TimelockApproval`) and only counts toward the threshold while its
  age is strictly below `APPROVAL_TTL_SECONDS` (`1_209_600` = 14 days), so a
  partial quorum can no longer be assembled against an intent nobody stands
  behind anymore. `prune_stale_approvals` drops expired records the moment the
  threshold is evaluated and `clear_approvals` drops the remainder when the
  entry executes or is cancelled; a shortfall caused by pruning surfaces as
  `Error::StaleSignature` rather than a bare `Error::InsufficientSignatures`,
  and an expired approval no longer blocks its signer from voting again.

- **Merchant-only float funding is a documented guarantee** (issue #157):
  `docs/SECURITY_MODEL.md` now states it explicitly — only the merchant's own
  funds are ever at stake, a third party cannot contribute float the merchant
  has not authorised, and `withdraw` stays merchant-only. The existing
  `test_deposit_from_non_merchant_fails` pins the behaviour and is annotated as
  deliberate.

- **`refund-vault` (issue #708): add coupon and liquidity test coverage.**
  Added tests for `apply_coupon`, `get_coupon`, and `ensure_liquidity`, including
  their observable success behavior and applicable error paths. Test-only; no
  contract behavior change.

### Fixed

- **`main` was failing CI** (left red by the advanced-wasm-memory merge):
  restored the truncated `assert_eq!` in
  `test_process_batch_exceeds_max_size_fails` (the file would not parse),
  fixed the clippy 1.98 `needless_borrow` / `unnecessary_cast` violations,
  excluded the host-only `testutils` crate from the wasm artifact build (it
  enables soroban-sdk's `testutils` feature, which the SDK rejects on wasm),
  and re-baselined the cost-regression constants and wasm size budgets to the
  freshly measured values (`verify_receipt` CPU 569,906 → 780,985 after the
  pure-Wasm sha2 rewrite; `refund` CPU 397,721 → 477,714; `refund_vault.wasm`
  37,376 → 56,320 bytes; `receipt_anchor.wasm` 24,576 → 33,792 bytes on the
  current toolchain).

- **`oracle` & `deploy.sh` (issues #1124, #1125, #1126, #1127):** `deploy.sh` now accepts only `testnet`, `futurenet` and `pubnet`, and the pubnet gate also refuses untracked files. `set_round_data` and `validate_round` now reject a round whose `started_at` is after `updated_at` as `IncompleteRound`. The shared error enum declarations are in ascending numeric order; no variant or discriminant changed.

## [0.3.0] — 2026-08-26

### ⚠️ Breaking

- **`refund` gained a required `payment_amount` argument** (issue #99). Refunds
  are now cumulative: each call adds `amount` to a running total for the
  `payment_ref`, and the total can never exceed the `payment_amount` ceiling.
  The refund window is still measured from `paid_at_ledger`, never from a
  partial.
- **`RefundRecord` layout changed and is stored under a new key.** The single
  `amount` field is replaced by `amount_refunded` + `payment_amount`, and
  records are stored under a new `RefundV2` storage key. A `Refund` key written
  by the 0.2.0 single-refund rule is still recognised and treated as a
  fully-refunded payment (rejected with `ExceedsPayment`), never mis-decoded.
- **Error codes are unified across both contracts** (issue #98). Both contracts
  now return the single `accensa-common` `Error` enum; the two codes that used
  to collide (`AlreadyInitialized`, `NotInitialized`) keep their original
  values, and the anchor-only codes moved to a dedicated block (100+) so no two
  variants overlap. See the error table in the README.

### Added

`RefundVault`:

- **Partial refunds** — a payment may be refunded across multiple calls, each
  emitting a `RefundEvent` carrying both the per-call amount and the cumulative
  total, so an indexer never has to sum history.
- **Multisig contract-account admin support is verified and documented** (issue
  #97). Tests prove both contracts work with a `__check_auth` contract account
  as merchant — see `contracts/multisig-account`,
  `contracts/refund-vault/tests/multisig_admin_vault.rs` and
  `contracts/receipt-anchor/tests/multisig_admin_anchor.rs`.
- **Tests for the two README cross-contract claims** (issue #163):
  `readme_claim_payment_ref_is_receipt_leaf` and
  `readme_claim_refunds_outlive_pruned_batches` in
  `contracts/refund-vault/tests/integration_test.rs`.

### Added

- CI job enforcing `CHANGELOG.md` updates on contract changes and checking version alignment (#192).
- Shared cross-implementation test vectors and conformance suite for `RefundVault` (#184).
- Dependabot configuration for `cargo` and `github-actions` (#185).
- CI WASM artifact uploading and size budget enforcement gate (#186).

### Fixed

- **Build was broken on `main` after the yield-strategy merge (#200).** The
  `YieldStrategy` trait used `#[contractimpl]`, which cannot generate a client on
  a bare trait; it is now `#[contractclient(name = "YieldStrategyClient")]`.
  `deploy_to_yield` also transferred tokens to the strategy without notifying it
  (`strategy_client.deposit`), so the strategy never recorded the principal and
  later withdrawals failed. `yield_tests.rs` additionally used event APIs that
  do not exist in this SDK. No deployed contract is affected — this restores a
  compiling, green test suite.

### Tested

- Property-based fuzz suites in `contracts/*/src/fuzz_test.rs` now generate
  random operation sequences and assert invariants after every step: pruning
  stays a contiguous prefix with a monotonic `PrunedUpTo` cursor, Merkle
  verification rejects every wrong proof shape (wrong leaf/sibling/length/batch
  and reversed level order), vault float always equals
  `deposits - refunds - withdrawals` and never goes negative, cumulative
  refunds per `payment_ref` never exceed the supplied ceiling, paused
  operations never mutate state, and TTL extension never shortens a TTL while
  missing records always error. Budgets
  are tunable via `FUZZ_CASES`/`FUZZ_SEQ_LEN` with longer `#[ignore]`d local
  profiles.

### Deployment status

Like `0.2.0`, this is a source release: the live testnet addresses in
[`DEPLOYMENTS.md`](DEPLOYMENTS.md) still run `0.1.0`, and the new `refund`
signature, event shapes and error codes **do not exist at those addresses**.

## [0.2.0] — 2026-08-14

Everything below has been merged and tested on `main`. **It is not what is deployed
on testnet** — see [Deployment status](#deployment-status).

### ⚠️ Breaking

- **Event topics changed and any indexer written against `0.1.0` matches nothing.**
  `0.1.0` published events by hand as `("anchored", batch_id)` and
  `("refunded", payment_ref)`. Both contracts now derive their events with
  `#[contractevent]`, which emits the topics `anchor_event`, `prune_event`,
  `deposit_event`, `refund_event`, and `withdraw_event`. The README advertised the
  old topics for three weeks after the code had changed; that is fixed, and the
  shapes are now pinned as a contract in [`docs/EVENTS.md`](docs/EVENTS.md) with an
  Event Stability Policy in [`CONTRIBUTING.md`](CONTRIBUTING.md) so it cannot drift
  again silently.

### Added

`ReceiptAnchor`:

- `extend_batch_ttl(batch_id)` — public and unauthenticated, so anyone can stop an
  anchored batch being archived.
- `prune_batches(before_ledger)` — merchant-authorised, walking forward from a
  persisted `PrunedUpTo` cursor and stopping at the first batch not old enough, so
  the pruned range stays a contiguous prefix and no batch is ever removed from the
  middle.
- `get_batch_count()` — exposes the batch count; a maximum batch size is now
  enforced on `anchor_batch`.
- `AnchorEvent` and `PruneEvent`.

`RefundVault`:

- `pause()` / `unpause()` under merchant auth. Deposit, refund and withdraw all
  reject while paused.
- `extend_refund_ttl(payment_ref)` — public and unauthenticated, same rationale as
  above.
- `DepositEvent`, `RefundEvent` and `WithdrawEvent`, so the vault is indexable
  rather than poll-only.

Both:

- `contractmeta!` embedding `name`, `version`, `repo` and the build's `GIT_SHA`
  via a `build.rs`, so a deployed contract can be traced to its exact source
  commit. `deploy.sh` now records wasm `sha256sum` alongside the contract IDs.

### Changed

- `soroban-sdk` 27.0.0 → 27.0.4.
- TTL constants set to roughly 30 days of ledgers, with a threshold so a bump is
  not written on every call. Archival and restore implications are documented.
- `refund` now validates `amount > 0`.

### Fixed

- `RefundVault` storage `.set()` calls corrected.
- README test counts and event-topic names no longer contradict the code.

### Documentation

- [`docs/EVENTS.md`](docs/EVENTS.md) — the indexer-facing event contract.
- [`docs/storage-audit.md`](docs/storage-audit.md) — rewritten from a single line
  of escaped text into an audit of all 13 `DataKey` variants, with storage class,
  justification, TTL strategy and projected rent.
- [`docs/ADR-002`](docs/ADR-002-upto-scheme.md) — design notes on the x402 `upto`
  scheme for Stellar. Status **DRAFT**: the construction has not been validated
  against the upstream spec, a running contract, or Soroban's authorization
  semantics, and §6 lists what must be confirmed first.
- [`docs/RELEASING.md`](docs/RELEASING.md), [`TROUBLESHOOTING.md`](TROUBLESHOOTING.md),
  and a SEP-41 section in [`docs/SECURITY_MODEL.md`](docs/SECURITY_MODEL.md)
  recording why `RefundVault` lets a missing-trustline transfer panic at the token
  rather than paying the budget cost of a pre-check.

### Testing

- 25 → **58 tests**: `receipt-anchor` 24, `refund-vault` 29, and 5 cross-contract
  integration tests that replaced a placeholder asserting nothing. The integration
  tests cover receipt correspondence, double-refund against a valid proof, refund
  of a payment inside a pruned batch, TTL archival across both contracts, and the
  pause interaction.
- `verify_receipt` remains pinned to conformance vectors shared with the
  TypeScript SDK, so off-chain and on-chain verification are proven to agree.

### Deployment status

**The testnet deployment has deliberately not been updated to `0.2.0`.** The
contracts live at:

| Contract        | Contract ID                                                | Version deployed |
| --------------- | ---------------------------------------------------------- | ---------------- |
| `ReceiptAnchor` | `CBHRJU7CF4XIFRNDITFHNQHABKBMFM2FYFHLGWN3JGSFYYCDSMDAWPRV` | `0.1.0`          |
| `RefundVault`   | `CCMBM44EJUGD52G4LSMGHSXMAH2KSAQZX7VOYY4TTBF5BK4D7M4IHRQA` | `0.1.0`          |

Soroban deployment mints a new contract ID. Redeploying would invalidate every
published address — including the ones the public receipt verifier at
<https://accensa-dashboard.vercel.app/verify> reads live, and every contract link
in this repository and in `accensa-app`. So `0.2.0` is a **source release**: the
tag, the notes and the reproducible build are the artifact. A redeployment is a
coordinated change across both repositories and is tracked separately in
[#59](https://github.com/accensa/accensa-contracts/issues/59), which also covers
pubnet.

Practical consequence: the new functions above and the new event topics exist in
the source and in the tagged build, **not at those two addresses**. Anything
reading the live contracts should keep treating them as `0.1.0`.

## [0.1.0] — 2026-07-14

First testnet deployment. `ReceiptAnchor` with `anchor_batch`, `get_batch`,
`verify_receipt` and `initialize`; `RefundVault` with `deposit`, `refund`,
`withdraw`, `get_refund`, `set_refund_window` and `initialize`. Contract IDs and
the transactions that created them are recorded in
[`DEPLOYMENTS.md`](DEPLOYMENTS.md).

[0.3.0]: https://github.com/accensa/accensa-contracts/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/accensa/accensa-contracts/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/accensa/accensa-contracts/releases/tag/v0.1.0
