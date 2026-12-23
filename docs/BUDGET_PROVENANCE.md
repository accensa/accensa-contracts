# Budget Provenance

This document traces every CPU/read/write ceiling committed in
[`budget.toml`](../budget.toml) back to the test that measures the operation,
the measured number that test reports, and the safety margin between the two.
It exists because a ceiling without a traceable source cannot be calibrated: a
reviewer cannot tell whether `cpu_limit = 3_286_000` is a tight gate or a value
that would let a threefold regression through. Every row below names the test,
so re-measuring and re-justifying a limit is a mechanical exercise.

See [`BENCHMARKS.md`](./BENCHMARKS.md) for the raw benchmark tables and the
methodology these numbers come from; this file is the mapping layer between
those measurements and the enforced configuration.

## How to read these numbers

Three different tools measure cost in this repository, under three different
conditions. A single operation therefore has up to three distinct numbers, and
they are **not** interchangeable:

| Tier | Tool | How it runs | What it gates | Source of truth |
|---|---|---|---|---|
| Report (`budget.toml` `*_limit`) | `cargo budget-report` (`soroban-budget-assert`) | Network simulation on testnet, needs a funded identity and fixture state | Post-merge `--check` on entries it can simulate | `budget.toml` `[functions.*]` |
| Tier A gate | `#[budget_cpu_lt(N)]` in `contracts/*/src/budget_test.rs` | Contract built for `wasm32v1-none`, invoked by the Soroban test host, CPU read from `env.cost_estimate()` | Per-PR, no network (`cargo test --features budget-assert`) | `budget_test.rs` macro argument |
| Test-host regression | `#[test]` baselines in `contracts/*/src/fuzz_test.rs` | Same budget accessors against the test host | CPU **and** memory, `baseline x 1.15` | `fuzz_test.rs` + `BENCHMARKS.md` |

The `*_limit` values in `budget.toml` are the **Report-tier** ceilings. The
authoritative per-PR gate is the **Tier A** macro suite. The two can legitimately
differ for the same function because they measure under different conditions
(a network-simulated invocation versus a bare test-host invocation); where they
do, both are listed below so neither looks like a typo.

**Margin policy.** Every Tier A gate is `baseline x 1.15` (a 15% tolerance),
rounded up to a committed ceiling (`budget.toml`, `BENCHMARKS.md`
section Methodology). A measured value above `baseline x 1.15` fails CI. The
"Headroom" figures below are the realised margin of the committed ceiling over
the freshest measurement (`ceiling / measured - 1`); each is >= 15% wherever the
rounding pushed the ceiling above the strict `x 1.15` line.

## ReceiptAnchor / ReceiptShard

### `anchor_batch` -- `anchor_batch_1`, `anchor_batch_500`, `anchor_batch_1000`

- **Committed ceiling:** `cpu_limit = 3_286_000` (identical for all three sizes).
- **Tier A test:** `budget_anchor_batch_count_{1,500,1000}` in
  `contracts/receipt-anchor/src/budget_test.rs`.
- **Measured (2026-12-17):** 2,632,134 CPU / 3,936,375 memory bytes -- the same
  for every size, because `anchor_batch` stores only the Merkle root and the
  scalar `count` in one `BatchRecord`; its cost is O(1) in `count`, not one
  entry per receipt (issue #1129).
- **Headroom:** 3,286,000 / 2,632,134 ~= **+24.8%**. The ceiling is the earlier
  committed gate (2,857,051 x 1.15, #419), retained as a conservative cap above
  the fresh measurement.
- **Read/write:** omitted -- these need a Tier B signed network measurement and
  none is committed for this entry point, so `cargo-budget-report` reports it
  without enforcing read/write.

### `verify_receipt` -- `verify_receipt_depth_1`, `verify_receipt_depth_10`

- **Committed ceilings:** `1_473_000` (depth 1), `3_621_000` (depth 10). The two
  proof depths have genuinely different costs and so get separate limits
  (issue #1130).
- **Tier A test:** `budget_verify_receipt_depth_1` / `_depth_10` in
  `contracts/receipt-anchor/src/budget_test.rs`.
- **Measured (2026-12-17):** 1,193,067 CPU (depth 1), 2,279,536 CPU (depth 10).
  Depth 10 hashes ten proof levels and measures ~1.91x the depth-1 cost.
- **Headroom:** depth 1 -- 1,473,000 / 1,193,067 ~= **+23.5%**; depth 10 --
  3,621,000 / 2,279,536 ~= **+58.8%**. The depth-10 ceiling is deliberately
  generous: proof length is bounded by `MAX_PROOF_LEN` (10), so the depth-10
  cap doubles as the whole-function ceiling.
- **Cross-check:** `BENCHMARKS.md` reports the per-depth CPU/memory table;
  CPU grows ~212k instructions per level, memory is flat.

### `prune_batches` -- `prune_batches_100`

- **Committed ceiling:** `cpu_limit = 22_212_000`, `read_limit = 20_000`,
  `write_limit = 20_000`.
- **Tier A test:** `budget_prune_batches_100` in
  `contracts/receipt-anchor/src/budget_test.rs` (fixture: shard 0, 100 batches
  anchored at ledger 100, pruned with `before_ledger = 500000`).
- **Measured (2026-12-17):** 17,452,777 CPU. Work is bounded on-chain by
  `MAX_PRUNE_BATCHES` (100), so a single invocation cannot exceed the 100-batch
  measurement (issue #1131).
- **Headroom:** 22,212,000 / 17,452,777 ~= **+27.3%**. Read/write ceilings are
  order-of-magnitude bounds for the 100-entry delete loop, not a signed Tier B
  figure; they report-and-enforce only under `cargo budget-report`.

## RefundVault

### `deposit`

- **Committed ceiling (Report tier):** `cpu_limit = 1_500_000`,
  `read_limit = 3_000`, `write_limit = 3_000`.
- **Tier A test:** `budget_deposit` in
  `contracts/refund-vault/src/budget_test.rs:78-79`, gate `1_600_000`.
- **Headroom:** the Tier A gate (1,600,000) and the Report ceiling (1,500,000)
  bracket the operation; the Report ceiling is the tighter of the two and is the
  value `cargo budget-report --check` enforces against the network simulation.

### `refund`

- **Committed ceiling (Report tier):** `cpu_limit = 2_000_000`,
  `read_limit = 5_000`, `write_limit = 3_000`.
- **Tier A test:** `budget_refund` in
  `contracts/refund-vault/src/budget_test.rs:87-88`, gate `2_870_000`.
- **Test-host regression:** `test_refund_resource_cost_budget`
  (`contracts/refund-vault/src/fuzz_test.rs:391-395`) measured 651,939 CPU /
  229,690 memory on 2026-11-18 (`BENCHMARKS.md`), gated at `baseline x 1.15`.
- **Why three numbers:** the test-host regression (651,939) is a bare test-host
  invocation; the Tier A gate (2,870,000) is a `wasm32v1-none` invocation through
  the Soroban host, which carries more fixed overhead; the Report ceiling
  (2,000,000) is the network-simulation cap. Each is correct for its own tool.
  The Report ceiling is deliberately set below the Tier A gate as a conservative
  network cap; raising it requires a signed Tier B measurement, not a copy of
  the Tier A gate.

### `claim_batch`, `withdraw`, `process_batch` -- intentionally omitted

These fund-moving entry points have **no** `[functions.*]` block in
`budget.toml`: a Tier B simulation cannot reach their body on a fresh deployment
(no admin / settlement token / pre-funded vault fixture), and a configured entry
whose simulation fails would make `--check` fail. They are omitted rather than
guessed (issue #1132). Tier A coverage, where it exists:

| Entry point | Tier A test | Gate | Measured (2026-12-17) |
|---|---|---|---|
| `claim_batch` | `budget_claim_batch` (`contracts/refund-vault/src/budget_test.rs:123`) | 12,800,000 | 9,483,981 |
| `withdraw` | none yet | -- | -- |
| `process_batch` | none yet | -- | -- |

## Updating a baseline

1. Re-measure (`cargo budget-report --derive-limits`, or re-run the Tier A macro
   with the limit temporarily raised to read the fresh number).
2. Apply the 15% tolerance and round up to a conservative ceiling.
3. Update both the `budget.toml` value **and** the matching row in this file, so
   the provenance never drifts from the configuration.
4. Never add a limit that is not traceable to a measurement named here.
