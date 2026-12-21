# CI Gates

This document describes the performance and correctness gates in
`.github/workflows/ci.yml` and how runner capacity is managed.

## Concurrency

The workflow declares a top-level concurrency group:

```yaml
concurrency:
  group: ${{ github.workflow }}-${{ github.ref }}
  cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}
```

- A newer push to the same branch (including an open pull request branch)
  cancels the superseded in-progress run. Only the latest commit runs.
- Runs on `main` are never cancelled, so a queue of merges finishes
  in order and post-merge gates (Tier B budget report, vector notification,
  repository dispatch) still complete.

## Execution budgets and runner optimization

The pipeline is one job (`ci`) to share one cargo cache and one set of WASM
builds across every gate. Earlier revisions ran separate jobs that compiled
the same workspace and WASMs repeatedly. The workflow keeps that shape:

- **One cargo cache** keyed on `Cargo.lock`, covering `~/.cargo/registry`,
  `~/.cargo/git` and `target/`.
- **One WASM build** (`stellar contract build` per `cdylib` manifest, then
  `scripts/optimize_wasm.sh`) serves clippy, tests, the Tier A budget
  assertions and the size gate.
- **Pinned tools** (`SOROBAN_COST_LINTER_TAG`, `DYLINT_VERSION`,
  `SOROBAN_BUDGET_ASSERT_REF`, `cargo-deny` 0.20.2, Stellar CLI 28.1.0 with
  a checksum) avoid surprise toolchain work on pull requests. The two
  Tollcraft tools install from the exact commit their tag points to
  (`SOROBAN_COST_LINTER_REV`, `SOROBAN_BUDGET_ASSERT_REV`), so moving a tag
  cannot change what CI runs. Bump the tag and the commit together.
- **Pinned sources.** Third-party actions are pinned to commit SHAs (the tag
  is kept as a comment, and Dependabot updates both), and the optional
  `budget_macros` dependency uses a fixed `rev`, not `branch = "main"`, so a
  change merged into soroban-budget-assert reaches this repo only through a
  reviewed bump here.
- **Merge-only work** (Tier B network budget report, `cargo-budget-report`
  install) is skipped on pull requests.
- **Superseded runs are cancelled** for non-`main` refs, so rapid pushes do
  not queue duplicate pipelines.

## Gate requirements

Every pull request must pass these gates:

| Gate | Command | Purpose |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | Canonical Rust formatting |
| Clippy | `cargo clippy --locked --all-targets -- -D warnings` | No warnings |
| Tests | `cargo test --locked --workspace` | Unit and integration tests |
| WASM size budget | `bash scripts/check_wasm_budget.sh` | Every checked contract has a numeric budget, a built artifact, fits under the 131072-byte ledger-entry deploy limit (130971 wasm bytes), and does not exceed its `.wasm-budget.json` entry. `treasury` and `cross_chain` are checked alongside the other deployable contracts. |
| Tier A budget assertions | `cargo test -p receipt-anchor -p refund-vault -p state-channel -p upto-authorization --features budget-assert` | Scaling operations stay under committed CPU/memory thresholds |
| Vector parity, local | `node contracts/receipt-anchor/scripts/build-vectors.mjs --check` | Generated vectors match `merkle-vectors.json` |
| Vector parity, cross-repo | hash comparison against `accensa-app` | Warns on PRs, fails on `main` |
| Cost linter | `cargo +$SOROBAN_COST_LINTER_NIGHTLY cost-lint --workspace` | Reports static cost findings |
| Supply chain | `cargo deny check` (pinned 0.20.2) with locked metadata | Advisories, bans, licenses, sources |
| Deploy smoke test | `bash tests/test_deploy.sh` | Dry-run validation of `deploy.sh` |
| Differential fuzz harness | `rustc --test tests/differential/bolero_test.rs` + bounded run | Bounded invariant campaign |
