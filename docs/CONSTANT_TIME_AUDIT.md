# Constant-Time Comparison Audit

**Issue:** #1070
**Helper:** [`contracts/common/src/constant_time.rs`](../contracts/common/src/constant_time.rs)
**Scope:** Every security-relevant byte-string comparison under `contracts/`.

## Purpose

`accensa_common::constant_time::constant_time_eq` stops byte-value timing
leaks. It does **not** hide the lengths of its operands. This document records:

1. the exact timing bound of the helper;
2. every comparison site in the workspace that compares digests, hash locks,
   commitments, roots, or signatures;
3. which sites need `constant_time_eq` and which compare public data;
4. how callers must normalize variable-length inputs to a fixed width.

## Timing bound of `constant_time_eq`

The helper compares `min(a.len(), b.len())` common-prefix bytes, then walks the
tail of `a` and the tail of `b`. The total number of byte operations is

```
min(a.len(), b.len()) + (a.len() - min) + (b.len() - min)
  = a.len() + b.len() - min(a.len(), b.len())
  = max(a.len(), b.len())
```

Time and Soroban host gas are linear in `max(a.len(), b.len())` and depend only
on the two lengths, never on the byte values. Two equal-length inputs take the
same time whether they match or differ. Two pairs of different lengths do
different work, so gas consumption reveals the lengths (and `min`/`max`).

**Bound:** byte values are constant-time; lengths are not secret. Any caller
that compares a secret-length input leaks that length.

## Caller guidelines: fixed-width inputs

Before passing a secret-derived operand to `constant_time_eq`:

- Hash variable-length data to a fixed 32-byte SHA-256 digest and compare the
  digests. All digests are 32 bytes, so the comparison cost is constant.
- If the original bytes must be compared directly, pad both operands to an
  agreed fixed width and bind the original length (for example, a fixed-width
  length prefix inside the hashed input, or an explicit length equality check
  on public lengths).
- Reject an input whose length is not the expected constant before comparison.
- Never pad with zeros without also binding the length: `constant_time_eq`
  already detects the length difference, but a digest of padded data would
  otherwise collide across different lengths.

In the current code base, every active call site compares two 32-byte values, so
no variable-length comparison occurs. Keep this property when adding new
callers.

## Comparison sites

Status values:

- **Constant-time** — uses `constant_time_eq`; fixed 32-byte operands.
- **Public data** — standard equality is intentional; both operands are public
  (roots, addresses, hashes already published on-chain, or plain counters).
- **Host crypto** — the host verifies the signature; no guest byte comparison.

| Site | Comparison | Operands / width | Status | Notes |
| --- | --- | --- | --- | --- |
| `contracts/state-channel/src/htlc.rs:293` (`resolve`) | `constant_time_eq(sha256(preimage), hash_lock)` | Two 32-byte values | **Constant-time** | Only active `constant_time_eq` call site. The preimage is secret-derived; its SHA-256 digest is fixed width, so length is not leaked. |
| `contracts/state-channel/src/hashlock.rs:153` (`verify_preimage`) | `digest != *hashlock` | Two 32-byte values | **Public data / follow-up** | The hash lock is public on-chain. Standard equality is a comparison against a public value, so it does not reveal the secret preimage. For consistency with `htlc.rs`, a future change may switch this fixed-width comparison to `constant_time_eq`; no length leak exists because both values are 32 bytes. |
| `contracts/state-channel/src/lib.rs:1356` (`verify_zk_commitment`) | `expected_hash != commitment` | Two 32-byte values | **Public data** | The commitment is public; both sides are fixed-width 32-byte hashes. No secret-length operand. |
| `contracts/state-channel/src/delegation.rs:61` | `channel_id != expected_channel_id` | `u64` identifiers | **Public data** | Channel ids are public integers, not secret bytes. |
| `contracts/refund-vault/src/lib.rs:1884` (`reveal`) | `digest != commitment_hash` | Two 32-byte values | **Public data** | The commitment hash is public (it keys the stored commit) and the reveal is public by design. Fixed-width 32-byte comparison, so no length leak. |
| `contracts/refund-vault/src/lib.rs:636` (`check_and_bump_user_nonce`) | `provided != expected` | `u64` nonces | **Public data** | Public replay-protection counters; no secret bytes. |
| `contracts/refund-vault/src/permit.rs:105` | `permit.nonce != expected_nonce` | `u64` nonces | **Public data** | Public counters. |
| `contracts/governance/src/timelock.rs:159` (`require_matured`) | `queued.call_hash != call_hash(...)` | Two 32-byte hashes | **Public data** | Queued call hashes are public governance state; integrity check, not a secret comparison. |
| `contracts/governance/src/simulation.rs:239` | `report.sim_hash != expected` | Two 32-byte hashes | **Public data** | Simulation report hash checked against a public expectation. |
| `contracts/receipt-anchor/src/merkle.rs:33` (`verify`) | `fold_proof(...) == root` | Two 32-byte roots | **Public data** | Anchored Merkle roots and receipt leaves are public. Standard equality avoids extra cost on the hot verification path. |
| `contracts/receipt-anchor/src/lib.rs:687` (`anchor_batch`) | `stored_root == root` | Two 32-byte roots | **Public data** | Duplicate-root check over public roots. |
| `contracts/receipt-shard/src/lib.rs:272` (`verify_receipt`) | `computed_hash == batch.root` | Two 32-byte roots | **Public data** | Public commitment data; documented at the call site. |
| `contracts/receipt-shard/src/lib.rs:212` | `prev.root != root` | Two 32-byte roots | **Public data** | Duplicate-root guard over public roots. |
| `contracts/cross-chain/src/wormhole.rs:252` (`verify_vaa`) | `recovered_addr != expected_addr` | Two 20-byte addresses | **Public data** | Guardian addresses come from the public VAA and guardian set; documented at the call site. |
| `contracts/receipt-anchor/src/signatures.rs` | Ed25519 verify (`env.crypto().ed25519_verify`) | Signature, message, key | **Host crypto** | Verification runs in the host, not through a guest byte loop. The callback traps on an invalid signature instead of returning a comparison result. |
| `contracts/receipt-anchor/src/incremental_merkle.rs` / `merkle.rs` (`hash_pair`) | `a <= b` lexicographic sort | Two 32-byte public nodes | **Public data** | Tree nodes are derived from public receipt hashes; the branch orders nodes, it does not compare a secret against a target. |
| `contracts/receipt-anchor/src/zk_verifier.rs` | Shape/length/all-zero checks | Public proof bytes | **Public data** | Structural pre-filter only; no secret comparison. |
| `contracts/common/src/constant_time.rs` tests | `constant_time_eq` cases | Fixed test vectors | **Test only** | Tests cover equal, differing, and length-mismatched inputs. |

## Audit method

The audit searched `contracts/` for equality and inequality operators on
digests, commitments, roots, preimages, hash locks, MACs, nonces, and
signatures, plus all callers of `constant_time_eq`. Findings were classified by
whether an operand can carry secret-derived bytes and whether the operand length
can vary.

## Rules for new code

1. Use `accensa_common::constant_time::constant_time_eq` when comparing a
   secret-derived byte string against an expected value (MAC, token, digest,
   hash-lock preimage digest).
2. Normalize both operands to the same fixed width first. Never pass a
   variable-length secret where its length is also secret.
3. Standard equality is acceptable for public data (anchored roots, published
   commitments, addresses, nonces), and should carry a short comment saying
   why it is safe.
4. Prefer host crypto verification (`ed25519_verify`, hash comparisons inside
   the host) where available instead of reimplementing a check in the guest.
5. If a new comparison site is added, update this document in the same change.

## Verification

The parity of the incremental tree and the documentation change for the helper
do not alter the constant-time algorithm. Run the constant-time unit tests with:

```sh
cargo test --locked -p accensa-common constant_time
```

Run the incremental Merkle parity suite (issue #1069) with:

```sh
cargo test --locked -p receipt-anchor --test incremental_merkle_parity
```
