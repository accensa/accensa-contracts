# `upto` Inactivity and Escrow Cancellation

This document specifies the inactivity timeout and buyer-triggered escrow
cancellation for the `upto` authorization contract
(`contracts/upto-authorization`). It complements
[`ADR-002-upto-scheme.md`](ADR-002-upto-scheme.md), which describes the
authorization and settlement construction.

> **Scope:** This is a specification of the behaviour implemented in
> [`contracts/upto-authorization/src/inactivity.rs`](../contracts/upto-authorization/src/inactivity.rs).
> It does not change contract execution logic.

## 1. Default inactivity window

The default inactivity window is:

```text
DEFAULT_INACTIVITY_LEDGERS = 518,400 ledgers
```

Source:
[`contracts/upto-authorization/src/inactivity.rs`](../contracts/upto-authorization/src/inactivity.rs)
(`DEFAULT_INACTIVITY_LEDGERS`).

The value is derived from the Stellar ledger close time of approximately
5 seconds:

```text
518,400 ledgers × 5 seconds/ledger = 2,592,000 seconds = 30 days
```

Ledger close time is an estimate, not a guarantee. A 30-day window is
approximately 30 calendar days, and the wall-clock time can move earlier or
later if ledger close times change. Integrators must compute deadlines in
**ledger sequence numbers**, not wall-clock timestamps.

The active window is stored in instance storage under
`DataKey::InactivityTimeout`. Until governance changes it, the contract
returns `DEFAULT_INACTIVITY_LEDGERS` from `get_inactivity_timeout()`.

### Governance override

Only the contract admin can change the window:

```rust
set_inactivity_timeout(env, ledgers: u32) -> Result<(), Error>
```

- The call requires `DataKey::Admin` authorization.
- Calling it before initialization returns `Error::NotInitialized`.
- `get_inactivity_timeout()` is read-only and returns the current value.
- The override applies to every authorization that is cancelled after the
  change, using the value read at cancellation time.
- The setting is instance state, not per-authorization state.

### Special value `0`

A timeout of `0` makes an authorization cancellable at the first ledger
strictly after its creation ledger. It does not make the authorization
cancellable in the same ledger in which it was created.

## 2. Deadline formula and the strict cutoff

Each authorization record stores the ledger in which it was created
(`created_ledger`). The cancellation deadline is:

```text
cancellation_deadline = created_ledger + inactivity_timeout
```

The addition uses saturating arithmetic. If `created_ledger + timeout`
overflows `u32`, the deadline is `u32::MAX` and the authorization never
becomes cancellable by inactivity.

Cancellation is allowed only when the current ledger is **strictly greater**
than the deadline:

```text
cancellable  ⇔  current_ledger > created_ledger + inactivity_timeout
```

At the deadline ledger itself, cancellation fails with `Error::NotInactive`.
The first ledger at which cancellation succeeds is
`created_ledger + inactivity_timeout + 1`.

The clock starts at **creation**, not at `record.expiry`. A long-dated
authorization therefore becomes cancellable after the inactivity window even
if its `expiry` ledger is still in the future. The window and the expiry are
independent checks:

- `settle` rejects the call when `current_ledger > record.expiry`
  (`Error::Expired`).
- `cancel_inactive_escrow` rejects the call when
  `current_ledger <= created_ledger + inactivity_timeout`
  (`Error::NotInactive`).

### Worked timing examples

Assume ledger close time is 5 seconds and the default window is 518,400
ledgers.

| Event | Ledger | Result |
| --- | --- | --- |
| `authorize` created the record | `L` | Record and allowance exist |
| Deadline | `L + 518,400` | Cancellation still fails: `NotInactive` |
| First cancellable ledger | `L + 518,401` | Buyer may call `cancel_inactive_escrow` |

If governance sets the timeout to `50` and the record is created at ledger
`10`:

| Current ledger | `cancel_inactive_escrow` result |
| --- | --- |
| `59` | `Err(NotInactive)` — before deadline |
| `60` | `Err(NotInactive)` — exactly at deadline `10 + 50` |
| `61` | `Ok(cap)` — released and record deleted |
| `62` | `Err(AuthorizationNotFound)` — record is already gone |

If the buyer calls `settle` at any ledger up to and including `record.expiry`,
the record is marked consumed. A consumed record cannot be cancelled later;
cancellation returns `Error::AlreadySettled`.

## 3. Cancellation permissions and procedure

### Who can trigger cancellation

The entry point is:

```rust
cancel_inactive_escrow(env, payment_id: BytesN<32>) -> Result<i128, Error>
```

The contract requires authorization from `record.from`, the buyer:

```rust
record.from.require_auth();
```

The merchant and facilitator do not sign the cancellation, and the admin does
not need to approve it. A transaction may be submitted by the buyer or by a
service that assembles the buyer's Soroban authorization entry, but the
buyer's authorization is always required. Without it, the call fails before
any allowance or storage is changed.

The cancellation path does not require the admin/facilitator signature that
`settle` requires. It also does not require the record to be expired.

### Procedure

`cancel_inactive_escrow(payment_id)` executes these steps:

1. Load the persistent `Authorization(payment_id)` record. If none exists,
   return `Error::AuthorizationNotFound`.
2. Reject consumed records with `Error::AlreadySettled`.
3. Compute `cancellation_deadline(created_ledger, timeout)` and reject the
   call with `Error::NotInactive` when
   `current_ledger <= cancellation_deadline`.
4. Require `record.from.require_auth()`.
5. Load `DataKey::Token`; if it is missing, return `Error::NotInitialized`.
6. Revoke the outstanding allowance by calling
   `approve(from = record.from, spender = contract, amount = 0,
   live_until_ledger = 0)` on the settlement token.
7. Delete the persistent `Authorization(payment_id)` record, reclaiming its
   storage rent.
8. Emit `EscrowCancelledInactivity` with:
   - `payment_id` (topic),
   - `from` (buyer),
   - `released` (the authorization cap),
   - `ledger` (the ledger that executed the cancellation).
9. Extend the contract instance TTL and return the released cap.

The contract never held the buyer's tokens. The "locked escrow" is the
SEP-41 allowance granted during `authorize`. Cancellation zeroes that
allowance and removes the record, so the dead authorization cannot be
settled later.

### Error summary

| Error | When returned |
| --- | --- |
| `AuthorizationNotFound` | No authorization exists for `payment_id` |
| `AlreadySettled` | The record was already settled (`consumed == true`) |
| `NotInactive` | `current_ledger <= created_ledger + inactivity_timeout` |
| `NotInitialized` | Contract has no configured token address |
| Auth failure | Caller did not supply `record.from` authorization |

## 4. Retry and settlement scheduling

Merchants and facilitators must settle before the buyer can cancel. The
latest ledger that can settle is bounded by `record.expiry`, while the buyer
can cancel from `created_ledger + inactivity_timeout + 1`. In practice the
safe settlement cutoff is the earlier of those two limits:

```text
safe_settle_deadline = min(record.expiry, created_ledger + inactivity_timeout)
```

Do not schedule a retry at the exact deadline ledger. Use a safety margin
and stop retrying once the deadline has passed.

### Recommended retry policy

- Read `get_inactivity_timeout()` and the authorization record's
  `created_ledger` and `expiry` after `authorize`.
- Compute `deadline = min(expiry, created_ledger + timeout)` in ledgers.
- Keep retry attempts for transient failures before `deadline`.
- Use bounded exponential backoff with jitter, for example 5 s, 10 s, 20 s,
  40 s, up to a cap, and never schedule an attempt after `deadline`.
- Use a safety margin expressed in ledgers (for example, stop retrying at
  `deadline - margin`) because transaction submission and inclusion consume
  ledgers. Convert time margins to ledgers with
  `ledgers = ceil(seconds / 5)`.
- If settlement is still unresolved at the deadline, stop retrying and treat
  the authorization as lapsed. The buyer may cancel it immediately after the
  deadline.
- For long metered sessions, request an authorization whose `expiry` is
  longer than the expected session and keep the inactivity timeout above the
  maximum expected gap between settlement attempts.

### Recommended merchant settlement cron cadence

Choose the cron interval so that multiple attempts fit before the deadline:

```text
attempts ≈ floor((deadline - created_ledger - safety_margin_ledgers)
                 / retry_interval_ledgers)
```

For the default 518,400-ledger window, a 1-minute cron leaves hundreds of
thousands of ledgers of headroom, but the actual constraint is the
authorization's `expiry`. For short `expiry` windows, poll more frequently
than the window and reserve at least one retry interval plus the safety
margin.

Example: an authorization created at ledger `1,000` with `expiry = 1,000,000`
and the default inactivity timeout has:

```text
inactivity_deadline = 1,000 + 518,400 = 519,400
safe_settle_deadline = min(1,000,000, 519,400) = 519,400
```

A facilitator that settles before ledger `519,400` prevents the buyer from
cancelling. At ledger `519,401`, the buyer can cancel if the record is still
unconsumed.

Example with a short expiry: created at ledger `1,000` with `expiry = 1,200`
and timeout `50`:

```text
inactivity_deadline = 1,000 + 50 = 1,050
safe_settle_deadline = min(1,200, 1,050) = 1,050
```

Settlement is valid through ledger `1,200`, but the buyer can cancel from
ledger `1,051`, so the facilitator must settle by ledger `1,050` to be safe.

## 5. Integration checklist

- Use ledger sequence numbers for all deadline calculations.
- Call `get_inactivity_timeout()` instead of hard-coding 518,400.
- Require the buyer's authorization for cancellation.
- Treat `current_ledger == deadline` as not yet cancellable.
- Track `created_ledger` from the authorization record or the
  `authorize_event`; the inactivity clock does not start at `expiry`.
- Handle `NotInactive`, `AlreadySettled`, `AuthorizationNotFound`, and
  `NotInitialized` explicitly.
- Index `EscrowCancelledInactivity` events to remove lapsed authorizations
  from off-chain state.

## References

- [`docs/ADR-002-upto-scheme.md`](ADR-002-upto-scheme.md) — `upto`
  settlement scheme and authorization model.
- [`contracts/upto-authorization/src/inactivity.rs`](../contracts/upto-authorization/src/inactivity.rs)
  — implementation, constant, and event definition.
- [`contracts/upto-authorization/src/inactivity_test.rs`](../contracts/upto-authorization/src/inactivity_test.rs)
  — tests covering the default, strict deadline edge, zero timeout, auth,
  and settled-record paths.
- [`contracts/upto-authorization/src/lib.rs`](../contracts/upto-authorization/src/lib.rs)
  — public entry points and settlement expiry rules.
