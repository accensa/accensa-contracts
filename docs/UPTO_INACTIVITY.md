# Cancelling an inactive `upto` authorization

A buyer can revoke an unused payment allowance without the merchant or
facilitator signing. Cancellation is explicit. Passing the inactivity deadline
does not transfer funds or automatically delete the authorization.

## Calculate the first cancellable ledger

Read `created_ledger` and `expiry` from `get_authorization(payment_id)` and
the current window from `get_inactivity_timeout()`. Only the admin can change
the window with `set_inactivity_timeout(ledgers)`. The contract reads the
current setting at cancellation, so a change can affect existing records.

The default is **518,400 ledgers**. At an assumed five seconds per ledger,
`518,400 × 5 ÷ 86,400 = 30` days. Use ledger sequence numbers for decisions
because actual close times vary.

```text
deadline = min(created_ledger + timeout, 4_294_967_295)
eligible for cancellation when current_ledger > deadline
```

At the deadline itself the contract returns `NotInactive`. For example, a
record created at ledger 10 with a window of 50 cannot be cancelled at 60.
The first eligible ledger is 61. A zero window permits cancellation on the
ledger after creation. If the sum saturates at the maximum u32 value, no
later ledger can satisfy the check.

## Buyer cancellation

1. Check that the record exists, remains unconsumed and has passed the deadline.
2. Call `cancel_inactive_escrow(payment_id)` with authorization from the
   buyer (`record.from`). A third party cannot cancel on its own.
3. On success, the contract zeroes the token allowance, removes the record,
   emits `EscrowCancelledInactivity` and returns the released cap. The buyer
   already held the tokens, so there is no separate refund transfer.

A missing record returns `AuthorizationNotFound`. A consumed record returns
`AlreadySettled`. Reconcile the payment before retrying either result.

## Merchant settlement and retries

Settlement expiry and cancellation use different clocks. Settlement fails
after `expiry`. Once the inactivity deadline passes, the buyer can cancel even
if expiry is later. Until cancellation succeeds, passing the inactivity
deadline alone does not prevent settlement.

For a scheduled settlement job, use `min(expiry, deadline)` as the last
ledger before either risk applies. Subtract a safety margin for polling,
backoff and transaction inclusion. For example, with expiry 1,000 and deadline
60, a ten-ledger margin gives a target of 50. At ledger 42 that leaves eight
ledgers (roughly 40 seconds) until the target. A once-per-minute job could
miss it. Trigger settlement immediately and use shorter retries within the
remaining budget.

Before retrying, check the last transaction result and refresh the record,
timeout and ledger sequence. Stop automatic retries if the record is gone,
consumed or past the safety target. Reconcile unresolved payments manually.

See [ADR 002](ADR-002-upto-scheme.md) for the settlement design,
[the cancellation implementation](../contracts/upto-authorization/src/inactivity.rs)
and [the ledger boundary tests](../contracts/upto-authorization/src/inactivity_test.rs).
