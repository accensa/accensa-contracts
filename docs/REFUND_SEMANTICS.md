# Refund Vault: Refund Semantics After Settle

This note documents how a refund is computed and recorded once a payment has
been settled, so merchants, indexers and integrators agree on the outcome.

## Cumulative ceiling

A `payment_ref` can be refunded more than once, but the **cumulative** refunded
amount can never exceed the original payment. The hard ceiling is
`payment_amount`:

- On the first refund for a `payment_ref` there is no stored record, so the
  caller-supplied `payment_amount` becomes the ceiling.
- On every later refund the stored record's `payment_amount` wins. The ceiling
  is fixed by the first claim and a later claim cannot raise it by passing a
  larger `payment_amount`. Passing a smaller one does not lower it either.
- The cumulative total (`previous_refunded + amount`) must stay at or below the
  ceiling. Going over returns `Error::ExceedsPayment`.

A non-positive ceiling admits nothing: `cumulative` is always strictly
positive, so `record_ceiling <= 0` also returns `Error::ExceedsPayment`.

## Legacy records

A record stored under the legacy `DataKey::Refund` key (pre-issue #99) denotes a
fully-refunded payment. `refund` rejects such a payment outright, and
`preview_settlement` returns `Error::ExceedsPayment` instead of reporting a
split.

## Partial refunds

`refund` takes an `amount` that may be smaller than `payment_amount`. Each
call refunds that slice and records the new cumulative total. The refund window,
deadline, cooldown, VDF and oracle gates are evaluated per call; the window is
measured from `paid_at_ledger`, never from a partial.

## Fee split and dust

The configured fee (basis points) is deducted from `amount`:

- `fee` rounds **up**. The fractional-token remainder goes to the protocol.
- `recipient_amount = amount - fee`. The buyer receives `recipient_amount`.
- `fee + recipient_amount == amount` exactly. No tokens are created or lost.

## What stays in the vault

`merchant_retained = ceiling - cumulative_refunded` after this settlement: the
part of the original payment that is not refunded and stays in the vault for the
merchant. The three figures (`recipient_amount`, `fee`, `merchant_retained`)
together with `cumulative_refunded` describe the full split.

## Verification

- `resolve_ceiling` and `split_amount` are the single implementations of the
  ceiling rule and the fee split. Both `refund` and `preview_settlement` call
  them, so the live path and any preview can never disagree.
- `preview_settlement` is read-only: it reports the breakdown (`recipient_amount`,
  `fee`, `merchant_retained`, `cumulative_refunded`) without changing state. It
  does **not** evaluate policy gates (window, deadline, cooldown, VDF, oracle),
  because those depend on the ledger the refund lands in. It answers "how is
  this amount split?", not "is this claim admitted?".
- Cumulative arithmetic uses checked addition (`add_amounts`); overflow returns
  `Error::MathOverflow` instead of aborting the host.

## Errors

- `InvalidAmount`: `amount <= 0`.
- `SelfTransfer`: the recipient (or fee recipient) is the contract itself.
- `ExceedsPayment`: cumulative refunds would pass the ceiling, or the record is
  a legacy fully-refunded payment.
- `MathOverflow`: cumulative sum overflows `i128`.
- `InsufficientFloat`: vault balance is below `amount` after recalling principal
  from the yield strategy.

## Batch entry points

- `claim_batch`: validates every claim first, then applies all gates and
  settlements. An invalid claim aborts the whole batch.
- `process_batch`: best-effort per item. Each item is settled independently;
  a failure on one item does not abort the rest.
- `refund` and `claim_batch` reject invalid arguments (non-positive amount,
  self-transfer) before acquiring the reentrancy lock, pause check or
  authorization, so an invalid request touches no state and consumes no nonce.
