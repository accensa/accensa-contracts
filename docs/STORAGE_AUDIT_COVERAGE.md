# Storage Audit Coverage: Governance, UptoAuthorization, CrossChain

[`storage-audit.md`](./storage-audit.md) audits Soroban storage for the two
original contracts (`ReceiptAnchor` and `RefundVault`). It predates three newer
crates, whose storage layouts, TTL policies and archival risk profiles were
therefore unrecorded. This document extends the audit to:

- **`Governance`** -- `contracts/governance/src/lib.rs:199`
- **`UptoAuthorization`** -- `contracts/upto-authorization/src/lib.rs:51`
- **`CrossChain`** -- `contracts/cross-chain/src/lib.rs:33` (plus the
  per-transport key spaces in `axelar.rs:88` and `layerzero.rs:114`)

Storage-class conventions are as in `storage-audit.md`: **Instance** loads with
the contract and archives as a unit; **Persistent** entries carry rent and can
be restored after archival; **Temporary** entries are deleted at TTL expiry and
**cannot** be restored -- so Temporary is used only where re-creation is
semantically safe or impossible-by-design.

TTL figures use the repo convention ~5 s/ledger: `518_400` ledgers ~= **30 days**,
`120_960` ~= **7 days**.

## Governance

`DataKey` -- `contracts/governance/src/lib.rs:199-250`.

| DataKey | Class | Contents | Size | TTL / archival notes |
|---|---|---|---|---|
| `TotalWeight` | Instance | `i128` (sum of quadratic weight) | Small | Archives with the instance; always loaded. |
| `ThresholdBps` | Instance | `u32` (`1..=10_000`) | Small | Quorum in bps of `TotalWeight`. |
| `VotingPeriod` | Instance | `u32` (ledgers) | Small | Window length; feeds proposal TTL sizing. |
| `ProposalCount` | Instance | `u64` | Small | Next proposal id; monotonic. |
| `OptimisticCount` | Instance | `u64` | Small | Next optimistic-proposal id. |
| `TotalDeposits` | Instance | `i128` | Small | Pro-rata base for ragequit redemption. |
| `TreasuryToken` | Instance | `Address` | Small | SEP-41 token backing ragequit withdrawals. |
| `MemberDeposit(Address)` | Persistent | `i128` | Small | One per member; survives independently, rent-bearing. |
| `Proposal(u64)` | Persistent | calldata + running tally | ~Medium | TTL extended to `VotingPeriod + RAGEQUIT_WINDOW (120_960) + PROPOSAL_TTL_GRACE (100)` on creation (`lib.rs:503-506`), so an approved proposal stays readable through the full 7-day ragequit window. `extend_ttl` threshold == target so a freshly written entry (at the network minimum) is actually extended, not skipped. |
| `Ragequit(u64, Address)` | Persistent | marker | Small | Records that a member ragequit against a proposal. |
| `Quarantined(Address)` | Persistent | `i128` | Small | Raw deposit a member burned on redemption. |
| `SimulationConfig` | Persistent | config | Small | Whether proposals must carry a simulation attestation. |
| `SimAttestation(u64)` | Persistent | report | ~Medium | Verified simulation report stored with a proposal. |
| `OptimisticProposal(u64)` | Persistent | payload + veto tally | ~Medium | Optimistic-proposal body. |
| `MemberVotingKey(Address)` | Persistent | LSAG public key | Small | Member's anonymous-voting key. |
| `VotingKeyMember(BytesN<32>)` | Persistent | `Address` | Small | Reverse index for registered LSAG keys. |
| `Voted(u64, Address)` | Temporary | marker | Small | "Already voted" guard. Safe as Temporary: it only needs to outlive the voting window; TTL is extended to the proposal's remaining TTL on write (`lib.rs:560-563`). |
| `Dissent(u64, Address)` | Temporary | marker | Small | Marks a vote *against*; TTL extended to the dissent window (`lib.rs:577-580`). |
| `OptimisticVeto(u64, Address)` | Temporary | marker | Small | Veto guard for an optimistic proposal. |
| `AnonymousVoting(u64)` | Temporary | marker | Small | Marks that a proposal has taken an anonymous vote and cannot then mix modes. |
| `KeyImage(u64, BytesN<32>)` | Temporary | marker | Small | Linkable LSAG key image already used for a proposal; TTL extended to the proposal's remaining TTL (`lib.rs:703-711`). |

**Archival risk.** The vote-tracking markers (`Voted`, `Dissent`,
`OptimisticVeto`, `AnonymousVoting`, `KeyImage`) are Temporary by design: a
proposal cannot be re-opened after it closes, so losing the markers after the
proposal itself expires is harmless. The risk to manage is the opposite -- a
`Proposal` entry archiving *before* its ragequit window ends. That is why
proposal TTL is sized to cover voting **plus** the 7-day ragequit window plus a
grace margin, and why the threshold equals the target (a write that does not
raise TTL would silently leave the entry at the network minimum).

## UptoAuthorization

`DataKey` -- `contracts/upto-authorization/src/lib.rs:51`. Policy constants:
`TTL_EXTEND = 518_400` (~30 days), `TTL_THRESHOLD = 100` (`lib.rs:117-119`).

| DataKey | Class | Contents | Size | TTL / archival notes |
|---|---|---|---|---|
| `Admin` | Instance | `Address` | Small | Set at `initialize`; instance TTL extended `(TTL_THRESHOLD, TTL_EXTEND)` on write (`lib.rs:134-136`). |
| `Token` | Instance | `Address` (SEP-41) | Small | Settlement token the contract's allowance is drawn from. |
| `InactivityTimeout` | Instance | `u32` (ledgers) | Small | Dormancy window for `cancel_inactive_escrow` (#435). |
| `Authorization(BytesN<32>)` | Persistent | authorization record (`from`, `to`, `cap`, `expiry`, `max_slippage_bps`) | ~Small | One per `payment_id`. Rent-bearing; archived entries can be restored, but an expired authorization (`expiry` past) is rejected at settle regardless of TTL. |
| `Signer(Address)` | Persistent | Ed25519 public key | Small | Per-buyer key authorized to sign `authorize_signed` digests (#416). |

**Archival risk.** `Authorization` entries have two independent lifetimes: the
Soroban **TTL** (rent) and the business-logic **`expiry`** ledger. Even if an
entry is kept alive by rent, `settle` fails `Expired` once `expiry` passes, so
TTL extension never resurrects a stale cap. Conversely, an authorization whose
TTL lapsed before `expiry` can be restored to settle within its window. Rent is
bounded per payment id and does not accumulate unboundedly: a settled or expired
authorization is not re-extended.

## CrossChain

The bridge's keys live in three key spaces: the core
(`contracts/cross-chain/src/lib.rs:33`), the Axelar transport
(`axelar.rs:88`), and the LayerZero transport (`layerzero.rs:114`). Both
transports share the policy `*_TTL_THRESHOLD = 100`, `*_TTL_EXTEND = 518_400`
(~30 days) (`axelar.rs:37-40`, `layerzero.rs:53-57`).

### Core (`lib.rs`)

| DataKey | Class | Contents | Size | Notes |
|---|---|---|---|---|
| `Admin` | Instance | `Address` | Small | Bridge administrator. |
| `Token` | Instance | `Address` | Small | Wrapped settlement token. |
| `DestinationChainId` | Instance | `u32` | Small | Target EVM chain id. |
| `NextSequence` | Instance | `u64` | Small | Outbound message sequence. |
| `Paused` | Instance | `bool` | Small | Emergency halt. |
| `GuardianSet(u32)` | Instance | guardian set | ~Medium | Indexed Wormhole guardian set. |
| `CurrentGuardianSetIndex` | Instance | `u32` | Small | Active guardian-set pointer. |
| `LzEndpoint` | Instance | `Address` | Small | Allowed LayerZero endpoint (#455). |
| `AxelarGateway` | Instance | `Address` | Small | Allowed Axelar gateway (#454). |

### Axelar transport (`axelar.rs`)

| DataKey | Class | Contents | Size | TTL / archival notes |
|---|---|---|---|---|
| `Credited(BytesN<32>)` | Persistent | `i128` | Small | Bridged amount credited to a recipient id; TTL extended `(100, 518_400)` on write (`axelar.rs:159`). |
| `MessageExecuted(String)` | Persistent | marker | Small | Replay guard for executed Axelar message ids; TTL extended `(100, 518_400)` (`axelar.rs:149`). |

### LayerZero transport (`layerzero.rs`)

| DataKey | Class | Contents | Size | Notes |
|---|---|---|---|---|
| `TrustedPeer(u32, BytesN<32>)` | Persistent | peer config | Small | Registered trusted peer per `(chain_id, sender)`. |
| `PeerNonce(u32, BytesN<32>)` | Persistent | `u64` | Small | Highest accepted packet nonce per peer channel. |
| `DisputeSettled(BytesN<32>)` | Persistent | marker | Small | Replay guard for settled dispute ids. |

**Archival risk.** The replay guards (`MessageExecuted`, `DisputeSettled`,
`PeerNonce`) are the sensitive entries: if one archived and a bridged message
could then be replayed, funds could be double-credited. They are **Persistent**,
not Temporary, precisely so they cannot silently expire, and each write extends
TTL by ~30 days. An archived replay guard halts the transaction (Soroban fails
rather than returning "not found") and can be restored with `RestoreFootprint`;
it never falls back to "unseen". `Credited` is also Persistent and rent-bearing;
its TTL is refreshed on every credit so an actively used recipient never
archives mid-flow.

## Rent reclamation

None of these three contracts deletes application state on a routine path (unlike
`ReceiptAnchor::prune_batches`). Reclamation is passive: Temporary governance
markers self-delete at TTL expiry, and expired `Authorization` / archived
cross-chain guards stop paying rent once no write re-extends them. No operator
action is required to reclaim rent, and no entry is removed while it still gates
a security-relevant decision.
