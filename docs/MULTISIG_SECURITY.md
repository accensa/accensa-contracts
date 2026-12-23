# Multisig Security Model and Operations

This document covers the operational governance safeguards of the
`multisig-account` crate: the delayed-execution queue for high-risk admin
operations, approval expiry, and the security guardian's cancellation and pause
powers. It complements the trust model in [SECURITY_MODEL.md](SECURITY_MODEL.md).

> **Scope note:** the timelock queue is implemented as the `timelock` module
> (`contracts/multisig-account/src/timelock.rs`). Its functions are called from
> a contract context by the account or integration code; they are not exposed as
> standalone top-level entry points by the `MultisigAccount` contract.

## Actors

| Actor | Powers | Limits |
| --- | --- | --- |
| Registered signer | Approve a queued transaction once while fresh; cancel a queued transaction during its delay; contribute weight to outbound authorizations. | Cannot approve as an unknown signer (`UnknownSigner`); cannot double-approve a fresh record (`AlreadyVoted`). |
| Queued transaction guardian | Cancel the specific queued transaction during its delay window. | Cannot cancel at or after `execution_ledger` (`TimelockNotExpired`). Is bound per queue entry. |
| Security guardian (`PauseGuardian`) | Call `pause` and `unpause` without the signer threshold. | Cannot approve/execute queued transactions; cannot appoint or clear a guardian (that needs the account's own threshold authorization). |
| Account itself | Threshold-authorized outbound calls; approve, execute or cancel queue entries; rotate signers/threshold, set/clear the security guardian, pause/unpause. | Blocked from outbound calls while paused. |
| Anyone else | No privileged actions. | Non-guardian, non-signer cancellation returns `Unauthorized`; non-authorized pause returns `Unauthorized`. |

## Queue Lifecycle

1. **Queue.** `queue_transaction(env, call_hash, execution_delay,
   required_approvals, guardian)` computes
   `execution_ledger = now + execution_delay` (saturating), allocates the next
   queue id from `DataKey::QueueCount`, and stores a `QueuedTransaction` with
   `approval_count = 0` and an empty approver list.
2. **Approve.** `approve_queued_transaction(env, queue_id, signer)` verifies
   the caller is a registered signer in persistent storage (`Error::UnknownSigner`
   otherwise). It first prunes stale approvals, rejects a fresh duplicate from
   the same signer (`Error::AlreadyVoted`), stamps a persistent
   `ApprovalRecord { created_at }` for the signer, appends the signer to the
   materialized `approvers` list, and updates `approval_count`.
3. **Cancel (during delay).** `cancel_queued_transaction(env, queue_id, caller)`
   loads the queue entry, rejects with `Error::TimelockNotExpired` if the
   current ledger is at or past `execution_ledger`, and requires `caller` to be
   the entry's `guardian` or a registered signer (`Error::Unauthorized`
   otherwise). It clears every approval record for the queue entry and removes
   the `QueuedTransaction` key.
4. **Execute (after delay).** `execute_queued_transaction(env, queue_id)` first
   checks the account is not paused (`Error::Paused`), then rejects with
   `Error::TimelockNotExpired` while `now < execution_ledger`. It prunes
   approvals aged to or past the 14-day TTL. If the fresh count is below
   `required_approvals`, it returns `Error::StaleSignature` when pruning removed
   approvals, otherwise `Error::InsufficientSignatures`. On success it clears
   all approval records and removes the queue entry before returning `Ok(())`.

## Delay Bounds

- `DEFAULT_TIMELOCK_DELAY = 34_560` ledgers, approximately 48 hours at 5 seconds
  per ledger. High-risk operations (signer set updates, threshold decreases,
  code upgrades) are expected to queue with this delay.
- The delay is caller-supplied per queue entry. The contract enforces the
  resulting `execution_ledger` strictly: execution before it is refused, and
  cancellation after it is refused. A deployment that needs a hard minimum
  delay for every operation must enforce that policy at the call site.
- Delay arithmetic uses `saturating_add`, so an extreme delay saturates instead
  of wrapping. Ledger sequence numbers are the clock; wall-clock timestamps are
  used only for approval expiry.
- Approval freshness: `APPROVAL_TTL_SECONDS = 1_209_600` (14 days). Ages are
  computed with `saturating_sub`; an approval whose age is at or beyond 14 days
  is stale at the boundary (`age == TTL` is expired). Stale approvals are removed
  from storage, `approval_count`, and `approvers`, and their signer may vote
  again. Clock skew that puts `created_at` in the future saturates to age `0`
  and is treated as fresh.

## Guardian Roles

### Per-transaction guardian

- Supplied when the transaction is queued and stored in
  `QueuedTransaction::guardian`.
- May cancel the transaction at any ledger before `execution_ledger`.
- Cannot cancel after the delay elapses; the transaction must then be executed
  or blocked by insufficient approvals.
- Cancellation is final: approval records are cleared and the queue entry is
  deleted, so re-approval cannot revive the same queue id.

### Security guardian (pause authority)

- Set or cleared with `set_guardian(Option<Address>)`, stored under
  `DataKey::PauseGuardian`. Setting or clearing requires the account's own
  threshold authorization (`env.current_contract_address().require_auth()`), so
  the guardian cannot appoint its own successor and a compromised guardian
  cannot persist itself.
- May call `pause(caller)` and `unpause(caller)` with its own address when it
  is the configured guardian, providing an emergency circuit breaker that does
  not depend on assembling a signer quorum. The role can be assigned to the
  same address as a per-transaction guardian or kept separate.
- While paused, `__check_auth` refuses any authorization context except calls
  to this account's own `pause`, `unpause`, `set_guardian`, and
  `rotate_signers_and_threshold`. Every outbound call (token transfers, admin
  calls, contract creation) and every other function is refused with
  `Error::Paused`.
- `execute_queued_transaction` also checks `require_not_paused` before doing
  anything, so no queued action can execute while the circuit breaker is on.

## Threat Mitigations

### Compromised signers

- **Below threshold:** outbound calls still require the configured signer
  weight (`__check_auth` sums registered signer weights and fails closed with
  `InsufficientSignatures` if the threshold entry is missing). A minority of
  compromised signers cannot authorize an outbound admin call.
- **Compromised signer plus a rogue queued operation:** an attacker who is a
  signer can approve a queue entry, but execution needs `required_approvals`
  fresh approvals. Honest signers see the queued call hash, the required
  approvals, and the guardian during the 48-hour delay; the guardian or any
  honest signer can cancel before `execution_ledger`.
- **Stale partial quorum:** approvals expire after 14 days and are pruned on the
  next approval or execution attempt, so a slow attacker cannot assemble a
  quorum long after the signers stopped supporting the action. Expiry is reported
  distinctly as `StaleSignature`, and expired approvals do not block a signer
  from voting again.
- **Lost signer or paused account:** the threshold can be lowered or signers
  rotated only through the account's own threshold authorization. The security
  guardian can pause and unpause without a quorum for incident containment, while
  recovery functions remain authorizable while paused.
- **Guardian compromise:** the pause guardian alone cannot execute queued
  transactions, rotate signers, change the threshold, or appoint a successor. A
  compromised pause guardian can deny service by pausing, but cannot move funds;
  the signer threshold can unpause and clear or replace the guardian.

### Rogue admin proposals

- **Queued high-risk calls:** a rogue signer or admin proposal must enter the
  queue with a call hash, delay, required approvals, and guardian. The vault
  stays unchanged during the delay, and the queue entry is readable for
  monitoring.
- **No execution before delay:** `execute_queued_transaction` returns
  `TimelockNotExpired` until `execution_ledger` is reached, so there is no
  same-ledger path from queueing to execution.
- **Cancellation window:** the guardian or any registered signer can cancel
  during the full delay; cancellation clears approvals and deletes the entry.
- **One queue entry per queue id:** queue ids are allocated monotonically from
  `QueueCount`; a consumed or cancelled entry is removed, so approval records
  and replay of an old queue id cannot succeed.
- **Paused-account kill switch:** if a rogue proposal is discovered before it
  can be cancelled, the security guardian or signer threshold can pause the
  account; while paused `__check_auth` refuses outbound authorizations and
  `execute_queued_transaction` returns `Error::Paused`.

## Emergency Response Runbooks

### Suspected compromised signer

1. Pause the multisig account. Any configured security guardian calls
   `pause(guardian)`; otherwise the honest signer threshold calls
   `pause(account)` (the account's own address authorized by threshold signers).
2. List pending queue entries with `get_queued_transaction(queue_id)` for every
   id from `1..=QueueCount` (or the queue's off-chain mirror). Confirm whether
   any entry has a malicious `call_hash`, high-risk target, or unexpected
   `guardian`.
3. Cancel every suspicious entry before its `execution_ledger`:
   `cancel_queued_transaction(queue_id, guardian)` by the entry guardian or a
   signer. Cancellation clears approvals and removes the entry.
4. Rotate the compromised signer out and, if needed, change the threshold with
   `rotate_signers_and_threshold(to_add, to_remove, new_threshold)`. This
   recovery call remains authorizable while paused.
5. After recovery, unpause with `unpause(caller)` from the security guardian or
   the account's threshold.

### Rogue queued admin proposal observed

1. Do not approve the entry. Record its queue id, `call_hash`,
   `required_approvals`, `guardian`, `approval_count`, and `execution_ledger`.
2. If the designated guardian is reachable and trustworthy, have the guardian
   call `cancel_queued_transaction(queue_id, guardian)`. Otherwise any
   registered signer can call the same function with its own address.
3. If the entry cannot be cancelled (for example the guardian is unavailable
   and signers cannot coordinate in time), have the security guardian call
   `pause(guardian)` (or the signer threshold pause the account). While paused,
   execution fails with `Error::Paused` and outbound authorizations are refused.
4. After the threat is cleared, unpause and investigate how the proposal was
   queued. Rotate any signer that approved it maliciously.

### Security guardian unavailable or suspected compromised

1. If the guardian is unavailable, the signer threshold can still `pause` and
   `unpause` by authorizing the account's own address, and can cancel queued
   entries as registered signers.
2. To replace or remove a compromised pause guardian, the signer threshold calls
   `set_guardian(Some(new_guardian))` or `set_guardian(None)`. This call
   requires the account's own threshold authorization, so the current guardian
   cannot block or perform the rotation.
3. Re-enable operations with `unpause(caller)` once a trusted guardian or the
   signer threshold is ready.
