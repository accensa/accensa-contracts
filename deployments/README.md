# Deployment Environment Records

This directory holds the machine-readable deployment records for Accensa
contracts. The human-readable deployment record is in
[`DEPLOYMENTS.md`](../DEPLOYMENTS.md), and the writer is
[`deploy.sh`](../deploy.sh).

## Files

| File | Role | Rewritten by `deploy.sh` |
| --- | --- | --- |
| `deployments/<network>.env` | Current live pointer for the network | Yes — replaced on every deploy |
| `deployments/<network>.history.env` | Append-only trail of every deploy | Yes — one block appended per deploy |

The network name is the value passed as `NETWORK` to `deploy.sh` (for example
`testnet`, `futurenet`, `pubnet`). Both files are dotenv text files: one
`KEY=VALUE` pair per line, UTF-8, no shell expansion, and no surrounding
quotes on values. Lines starting with `#` are comments.

`pubnet.env` is intentionally a placeholder record until the first pubnet
deployment. Values such as `<pending-deployment>` are not valid live
configuration and must not be consumed by a production integration.

## Authoritative variable schema

The table below is the canonical schema for `<network>.env` and for each
dated block in `<network>.history.env`. `deploy.sh` generates every required
key on each successful deploy.

### Required keys (current pointer and history blocks)

| Key | Type | Format | Consumers | Notes |
| --- | --- | --- | --- | --- |
| `NEXT_PUBLIC_RECEIPT_ANCHOR_ID` | Contract ID | 56-character Stellar StrKey starting with `C` | Web dashboard, SDKs, indexers, scripts | Deployed `ReceiptAnchor` contract |
| `NEXT_PUBLIC_REFUND_VAULT_ID` | Contract ID | 56-character Stellar StrKey starting with `C` | Web dashboard, SDKs, indexers, scripts | Deployed `RefundVault` contract |
| `MERCHANT_ADDRESS` | Account or contract address | 56-character `G...` account StrKey or `C...` contract StrKey | Web dashboard, SDKs, scripts | Admin/merchant identity used during initialization; may be a multisig contract account |
| `TOKEN_ADDRESS` | Contract ID | 56-character Stellar StrKey starting with `C` | Web dashboard, SDKs, indexers, scripts | Settlement token (Stellar Asset Contract); testnet defaults to native XLM SAC |
| `REFUND_WINDOW_LEDGERS` | Unsigned integer (`u32`) | Decimal digits, no separators | RefundVault clients, indexers, scripts | Refund window in ledgers; 17,280 ledgers is about 24 hours at 5 seconds per ledger |
| `RECEIPT_ANCHOR_VERSION` | Semver string | `MAJOR.MINOR.PATCH` | Indexers, verifiers, scripts | Package version of `contracts/receipt-anchor` at deploy time |
| `RECEIPT_ANCHOR_WASM_HASH` | SHA-256 hex string | 64 lowercase hexadecimal characters | Verifiers, indexers, scripts | Installed WASM hash for `ReceiptAnchor` |
| `REFUND_VAULT_VERSION` | Semver string | `MAJOR.MINOR.PATCH` | Indexers, verifiers, scripts | Package version of `contracts/refund-vault` at deploy time |
| `REFUND_VAULT_WASM_HASH` | SHA-256 hex string | 64 lowercase hexadecimal characters | Verifiers, indexers, scripts | Installed WASM hash for `RefundVault` |

### Additional keys present only in history blocks

`deploy.sh` also appends the following keys to
`<network>.history.env`. They are optional in a history block for records
written by older versions of `deploy.sh`, but are expected in new blocks.

| Key | Type | Format | Consumers | Notes |
| --- | --- | --- | --- | --- |
| `RECEIPT_SHARD_WASM_HASH` | SHA-256 hex string | 64 lowercase hexadecimal characters | Verifiers, indexers | Installed WASM hash for the `ReceiptShard` used by the router |
| `REFUND_POLICY_TIME_ID` | Contract ID | 56-character Stellar StrKey starting with `C` | Verifiers, indexers | Deployed time-based refund policy contract |
| `REFUND_POLICY_TIME_WASM_HASH` | SHA-256 hex string | 64 lowercase hexadecimal characters | Verifiers, indexers | Installed WASM hash for the time-based refund policy |

### Network prefixes and naming rules

- `NEXT_PUBLIC_*` keys are safe to expose to the browser and are consumed by
  the dashboard and web applications.
- Contract IDs and token addresses are always Stellar contract StrKeys
  (`C...`). Account addresses are Stellar account StrKeys (`G...`) unless the
  admin is a contract account (`C...`).
- File names encode the network prefix: `testnet.env`, `pubnet.env`,
  `futurenet.env`. There is no implicit network fallback when parsing a file;
  the consumer chooses the network file explicitly.

## Fallback and default rules

These defaults belong to `deploy.sh`, not to a deployed `.env` file:

| Setting | Default | Rule |
| --- | --- | --- |
| `NETWORK` | `testnet` | Override with `NETWORK=<network>` or `--network <network>` |
| `IDENTITY` | `deployer` | Override with `IDENTITY=<name>` |
| `REFUND_WINDOW_LEDGERS` | `17280` | Override with `REFUND_WINDOW_LEDGERS=<ledgers>` or `--refund-window <ledgers>` |
| `TOKEN` on `testnet` / `futurenet` | Native XLM SAC `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC` | Applied automatically when `TOKEN` is unset |
| `TOKEN` on `pubnet` | No default | Must be supplied explicitly; a mainnet vault cannot be initialized with a test asset by omission |
| Missing `TOKEN_ADDRESS` in a written file | None | Consumers must fail closed rather than guess a token |

Once `deploy.sh` writes a current pointer file, all required keys are present
with concrete values. Consumers should validate the file and reject missing
or placeholder values.

## Validation guidelines

A validator should check every required key and fail closed on any mismatch:

- All 9 required keys must be present exactly once per current pointer file.
- Duplicate keys are an error.
- `NEXT_PUBLIC_RECEIPT_ANCHOR_ID`, `NEXT_PUBLIC_REFUND_VAULT_ID`,
  `MERCHANT_ADDRESS`, and `TOKEN_ADDRESS` must be valid Stellar StrKeys with
  a valid CRC-16 checksum. Contract addresses start with `C`; non-contract
  account addresses start with `G`.
- `REFUND_WINDOW_LEDGERS` must parse as a base-10 unsigned 32-bit integer
  and be greater than zero for live deployments.
- `RECEIPT_ANCHOR_VERSION` and `REFUND_VAULT_VERSION` must match
  `^[0-9]+\.[0-9]+\.[0-9]+$`.
- `RECEIPT_ANCHOR_WASM_HASH` and `REFUND_VAULT_WASM_HASH` must match
  `^[0-9a-f]{64}$` (lowercase only).
- History-only keys, when present, follow the same contract-ID and SHA-256
  formats.
- Placeholder values such as `<pending-deployment>` are valid only in a
  committed placeholder file that explicitly says no deployment has been
  performed. A live parser must reject them.
- Comments in `.env` files use the same header order:
  `# Generated by deploy.sh on <timestamp>`, `# Network: <network>`,
  `# Commit: <sha>`, followed by the current/history description line.

## Template for a current pointer

```dotenv
# Generated by deploy.sh on 2026-01-01T00:00:00Z
# Network: testnet
# Commit: <40-character git sha>
# Current ids for testnet. Every past deploy is kept in testnet.history.env.
NEXT_PUBLIC_RECEIPT_ANCHOR_ID=C...
NEXT_PUBLIC_REFUND_VAULT_ID=C...
MERCHANT_ADDRESS=G...
TOKEN_ADDRESS=C...
REFUND_WINDOW_LEDGERS=17280
RECEIPT_ANCHOR_VERSION=0.3.0
RECEIPT_ANCHOR_WASM_HASH=<64 lowercase hex characters>
REFUND_VAULT_VERSION=0.3.0
REFUND_VAULT_WASM_HASH=<64 lowercase hex characters>
```

## Editing rules

- Do not hand-edit `<network>.env` after a real deployment; `deploy.sh`
  rewrites it from the deployed contract IDs and artifacts.
- `deployments/testnet.env` is kept aligned with this schema so consumers
  can parse every committed network record with the same key set.
- Do not remove active contract IDs from committed deployment files.
- Update this schema and `deploy.sh` together if a new key is added.
- Keep `docs/MAINNET_DEPLOYMENT.md`, `DEPLOYMENTS.md`, and
  `deployments/pubnet-usdc-sac.md` consistent with the pubnet record.

## Related files

- [`DEPLOYMENTS.md`](../DEPLOYMENTS.md) — human-readable deployment history
  and verification commands.
- [`docs/MAINNET_DEPLOYMENT.md`](../docs/MAINNET_DEPLOYMENT.md) — pubnet
  pre-deployment checklist.
- [`docs/ADR-002-upto-scheme.md`](../docs/ADR-002-upto-scheme.md) — context
  for `upto` contract deployments and consumer configuration.
