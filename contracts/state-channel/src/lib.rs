#![no_std]

#[cfg(all(test, feature = "budget-assert"))]
mod budget_test;
#[cfg(test)]
mod close_test;
#[cfg(test)]
mod crypto_test;
#[cfg(test)]
mod delegation_test;
#[cfg(test)]
mod hashlock_overflow_test;
#[cfg(test)]
mod hashlock_test;
#[cfg(test)]
mod htlc_overflow_test;
#[cfg(test)]
mod htlc_test;
#[cfg(test)]
mod multi_asset_test;
#[cfg(test)]
mod splice_test;
#[cfg(test)]
mod test;
#[cfg(test)]
mod watchtower_test;

use accensa_common::{storage::extend_instance_ttl, Error};
use close::MutualCloseState;
use multi_asset::{MultiAssetChannel, MultiAssetState};
use nonce::NonceWindow;
use soroban_sdk::{
    contract, contractevent, contractimpl, contractmeta, contracttype, xdr::ToXdr, Address, Bytes,
    BytesN, Env, Map,
};

contractmeta!(key = "name", val = "StateChannel");
contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
contractmeta!(
    key = "repo",
    val = "https://github.com/accensa/accensa-contracts"
);

/// Channel state machine phases.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelPhase {
    /// Channel is open, states can be submitted.
    Open,
    /// Sender has closed the channel; dispute window is active.
    Closed,
    /// A dispute has been filed against the cooperative close; counter
    /// evidence can still be submitted while the dispute window is open,
    /// and `finalize_dispute` settles it once the window expires.
    Disputed,
    /// Channel has been finalized (either after dispute window or by claim).
    Finalized,
}

/// Persistent record for an open or recently closed channel.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Channel {
    /// The off-chain sender (merchant) who signs state updates.
    pub sender: Address,
    /// The on-chain receiver (agent) who can claim or dispute.
    pub receiver: Address,
    /// Escrowed token amount locked in the channel.
    pub amount: i128,
    /// Latest submitted state nonce (monotonically increasing).
    pub nonce: u64,
    /// Cumulative amount the receiver is entitled to, as of the latest state.
    pub balance: i128,
    /// The channel's lifecycle phase.
    pub phase: ChannelPhase,
    /// Ledger at which the channel was opened; used for timeout checks.
    pub opened_at: u32,
    /// Ledger at which the channel was closed; `0` if still open.
    pub closed_at: u32,
    /// Ledger at which a dispute was initiated; `0` if no dispute pending.
    pub disputed_at: u32,
    /// Number of times a late counter-proof has extended the dispute window
    /// (issue #431). Bounded by `dispute::MAX_DISPUTE_EXTENSIONS`.
    pub dispute_extensions: u32,
    /// Number of ledgers the dispute window remains open after `close_channel`.
    pub challenge_period: u32,
    /// Ed25519 public key used to verify off-chain state signatures.
    pub sender_pubkey: BytesN<32>,
    /// Sliding-window bitmap of consumed nonces (issue #374). Accepts
    /// in-window nonces exactly once, in any order, and rejects replays
    /// even after the window has slid past them.
    pub nonce_window: NonceWindow,
}

/// A signed state update submitted by anyone.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateUpdate {
    /// Monotonically increasing nonce; prevents replay.
    pub nonce: u64,
    /// Cumulative amount the receiver is entitled to at this nonce.
    pub balance: i128,
}

/// Data keys for contract storage.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Admin,
    Channel(u64),
    ChannelCount,
    Token,
    /// Maximum number of ledgers a channel can stay open before it expires.
    MaxChannelLifetime,
    /// Persistent: a multi-asset channel (issue #423). Shares the
    /// `ChannelCount` id sequence with single-asset channels.
    MultiAssetChannel(u64),
    /// Instance: the receiver's Ed25519 key for a channel, used to verify
    /// its half of a mutual close (issue #412).
    ReceiverPubkey(u64),
    /// Persistent: a single HTLC hop on a channel (issue #458).
    Htlc(u64, u64),
    /// Persistent: number of HTLC hops ever added to a channel.
    HtlcCount(u64),
    /// Persistent: total escrow reserved by a channel's pending HTLCs.
    HtlcReserved(u64),
    /// Instance: a channel's watchtower bounty configuration (issue #459).
    Bounty(u64),
    /// Persistent: a Lightning-style hashlock payment on a channel
    /// (issue #488).
    HashlockPayment(u64, u64),
    /// Persistent: number of hashlock payments ever added to a channel.
    HashlockPaymentCount(u64),
    /// Persistent: total escrow reserved by a channel's pending hashlock
    /// payments.
    HashlockReserved(u64),
}

/// Emitted when a channel is opened.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChannelOpenedEvent {
    #[topic]
    /// Channel id assigned by `open_channel` (the incremented
    /// `DataKey::ChannelCount`, first channel `1`).
    pub channel_id: u64,
    /// Address that escrowed `amount` for the channel in `open_channel`;
    /// state updates verify against the `sender_pubkey` supplied there.
    pub sender: Address,
    /// Address recorded by `open_channel`; `claim` pays the channel balance
    /// to it, and it may dispute a close during the challenge period.
    pub receiver: Address,
    /// Escrowed token amount locked in by `open_channel`, in the settlement
    /// token's smallest unit.
    pub amount: i128,
    /// Dispute window in ledgers stored on the channel by `open_channel`: the
    /// caller's value after `effective_challenge_period` maps `0` to the
    /// default and caps larger values at `MAX_CHALLENGE_PERIOD`.
    pub challenge_period: u32,
}

/// Emitted when a signed state update is submitted on-chain.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateUpdatedEvent {
    #[topic]
    pub channel_id: u64,
    pub nonce: u64,
    pub balance: i128,
}

/// Emitted when the sender cooperatively closes the channel.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChannelClosedEvent {
    #[topic]
    pub channel_id: u64,
    pub balance: i128,
    pub closed_at: u32,
}

/// Emitted when a receiver disputes a close with a newer state.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeEvent {
    #[topic]
    pub channel_id: u64,
    pub nonce: u64,
    pub balance: i128,
    /// Ledger at which the dispute was initiated; starts the dispute window.
    pub disputed_at: u32,
}

/// Emitted when a dispute is finalized after the dispute window expires.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeFinalizedEvent {
    #[topic]
    pub channel_id: u64,
    /// Amount paid to the receiver per the last verified state.
    pub receiver_payout: i128,
    /// Remainder of the escrow returned to the sender.
    pub sender_refund: i128,
}

/// Emitted when the receiver claims funds after the dispute window expires.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClaimEvent {
    #[topic]
    pub channel_id: u64,
    pub amount: i128,
    pub recipient: Address,
}

/// Emitted when the administrator updates the maximum channel lifetime.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MaxLifetimeUpdatedEvent {
    #[topic]
    pub admin: Address,
    pub previous_lifetime: u32,
    pub new_lifetime: u32,
}

/// Default dispute challenge period: ~1 hour at ~5 s/ledger = 720 ledgers.
const DEFAULT_CHALLENGE_PERIOD: u32 = 720;

/// Maximum challenge period: ~24 hours = 17,280 ledgers.
const MAX_CHALLENGE_PERIOD: u32 = 17_280;

/// Default channel lifetime: ~7 days = 1,209,600 ledgers.
const DEFAULT_MAX_CHANNEL_LIFETIME: u32 = 1_209_600;

/// TTL for channel storage entries (~30 days).
const TTL_EXTEND: u32 = 518_400;
const TTL_THRESHOLD: u32 = 100;

/// `0` selects the default challenge period; anything larger is capped.
fn effective_challenge_period(challenge_period: u32) -> u32 {
    if challenge_period == 0 {
        DEFAULT_CHALLENGE_PERIOD
    } else {
        challenge_period.min(MAX_CHALLENGE_PERIOD)
    }
}

#[contract]
pub struct StateChannel;

#[contractimpl]
impl StateChannel {
    /// Initialize the state channel factory with a settlement token.
    pub fn initialize(env: Env, token: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Token) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Token, &token);
        env.storage().instance().set(&DataKey::ChannelCount, &0u64);
        env.storage()
            .instance()
            .set(&DataKey::MaxChannelLifetime, &DEFAULT_MAX_CHANNEL_LIFETIME);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Open a new unidirectional state channel.
    ///
    /// `sender` locks `amount` tokens in escrow. `sender_pubkey` is the
    /// Ed25519 public key used to verify off-chain state signatures. The
    /// channel expires after `MaxChannelLifetime` ledgers if not closed.
    pub fn open_channel(
        env: Env,
        sender: Address,
        receiver: Address,
        sender_pubkey: BytesN<32>,
        amount: i128,
        challenge_period: u32,
    ) -> Result<u64, Error> {
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        sender.require_auth();

        if receiver == env.current_contract_address() || sender == receiver {
            return Err(Error::InvalidAmount);
        }

        let token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;

        let contract_addr = env.current_contract_address();
        soroban_sdk::token::Client::new(&env, &token).transfer(&sender, &contract_addr, &amount);

        let channel_id: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ChannelCount)
            .unwrap_or(0)
            + 1;

        let effective_challenge = effective_challenge_period(challenge_period);

        let channel = Channel {
            sender: sender.clone(),
            receiver: receiver.clone(),
            amount,
            nonce: 0,
            balance: 0,
            phase: ChannelPhase::Open,
            opened_at: env.ledger().sequence(),
            closed_at: 0,
            disputed_at: 0,
            dispute_extensions: 0,
            challenge_period: effective_challenge,
            sender_pubkey,
            nonce_window: NonceWindow::empty(&env, channel_id),
        };

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        env.storage()
            .instance()
            .set(&DataKey::ChannelCount, &channel_id);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        ChannelOpenedEvent {
            channel_id,
            sender,
            receiver,
            amount,
            challenge_period: effective_challenge,
        }
        .publish(&env);

        Ok(channel_id)
    }

    /// Submit a signed state update for an open channel.
    pub fn update_state(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
    ) -> Result<(), Error> {
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Open {
            return Err(Error::ChannelNotOpen);
        }

        Self::verify_state_signature(&env, &channel, &state, &signature)?;

        Self::apply_state_update(&env, channel_id, &mut channel, &state)
    }

    /// Submit a state update signed by a delegated ephemeral key.
    pub fn update_state_delegated(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
        certificate: DelegationCertificate,
        cert_signature: BytesN<64>,
    ) -> Result<(), Error> {
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Open {
            return Err(Error::ChannelNotOpen);
        }

        Self::verify_delegated_state_signature(
            &env,
            &channel,
            channel_id,
            &state,
            &signature,
            &certificate,
            &cert_signature,
        )?;

        Self::apply_state_update(&env, channel_id, &mut channel, &state)
    }

    /// Cooperatively close the channel with the latest agreed state.
    pub fn close_channel(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
    ) -> Result<(), Error> {
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Open {
            return Err(Error::ChannelNotOpen);
        }

        let max_lifetime: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxChannelLifetime)
            .unwrap_or(DEFAULT_MAX_CHANNEL_LIFETIME);
        if env.ledger().sequence() > channel.opened_at + max_lifetime {
            return Err(Error::ChannelExpired);
        }

        Self::verify_state_signature(&env, &channel, &state, &signature)?;

        if state.balance < 0
            || state
                .balance
                .checked_add(htlc::reserved(&env, channel_id))
                .and_then(|committed| committed.checked_add(hashlock::reserved(&env, channel_id)))
                .is_none_or(|committed| committed > channel.amount)
        {
            return Err(Error::ExceedsPayment);
        }

        // A cooperative close is signed by the sender, so its nonce need not
        // beat `channel.nonce` — but it must never lower the recorded
        // high-water mark, and its nonce is consumed best-effort: reusing an
        // already-consumed nonce at close time is tolerated (the sender may
        // co-sign a close with the last submitted state), while a fresh one
        // joins the window so it cannot be replayed later.
        let _ = channel.nonce_window.consume(&env, state.nonce);
        channel.nonce = channel.nonce.max(state.nonce);
        channel.balance = state.balance;
        channel.phase = ChannelPhase::Closed;
        channel.closed_at = env.ledger().sequence();

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        ChannelClosedEvent {
            channel_id,
            balance: state.balance,
            closed_at: channel.closed_at,
        }
        .publish(&env);

        Ok(())
    }

    /// Cooperatively close the channel using a state signed by a delegated ephemeral key.
    pub fn close_channel_delegated(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
        certificate: DelegationCertificate,
        cert_signature: BytesN<64>,
    ) -> Result<(), Error> {
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Open {
            return Err(Error::ChannelNotOpen);
        }

        let max_lifetime: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxChannelLifetime)
            .unwrap_or(DEFAULT_MAX_CHANNEL_LIFETIME);
        if env.ledger().sequence() > channel.opened_at + max_lifetime {
            return Err(Error::ChannelExpired);
        }

        Self::verify_delegated_state_signature(
            &env,
            &channel,
            channel_id,
            &state,
            &signature,
            &certificate,
            &cert_signature,
        )?;

        if state.balance < 0
            || state
                .balance
                .checked_add(htlc::reserved(&env, channel_id))
                .and_then(|committed| committed.checked_add(hashlock::reserved(&env, channel_id)))
                .is_none_or(|committed| committed > channel.amount)
        {
            return Err(Error::ExceedsPayment);
        }

        let _ = channel.nonce_window.consume(&env, state.nonce);
        channel.nonce = channel.nonce.max(state.nonce);
        channel.balance = state.balance;
        channel.phase = ChannelPhase::Closed;
        channel.closed_at = env.ledger().sequence();

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        ChannelClosedEvent {
            channel_id,
            balance: state.balance,
            closed_at: channel.closed_at,
        }
        .publish(&env);

        Ok(())
    }

    /// Dispute a cooperative close by submitting a newer signed state.
    ///
    /// Must be filed within the challenge period of the close. On success the
    /// channel transitions `Closed -> Disputed` and the dispute window is
    /// re-armed from the current ledger; anyone may then submit
    /// counter-evidence (a yet-newer signed state) while that window is open,
    /// or call [`finalize_dispute`](Self::finalize_dispute) once it expires.
    pub fn dispute(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
    ) -> Result<(), Error> {
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Closed {
            return Err(Error::ChannelNotOpen);
        }

        crate::dispute::ensure_window_open(&env, channel.closed_at, channel.challenge_period)?;

        Self::verify_state_signature(&env, &channel, &state, &signature)?;

        if state.balance < 0
            || state
                .balance
                .checked_add(htlc::reserved(&env, channel_id))
                .and_then(|committed| committed.checked_add(hashlock::reserved(&env, channel_id)))
                .is_none_or(|committed| committed > channel.amount)
        {
            return Err(Error::ExceedsPayment);
        }
        // Disputed state must not regress the recorded balance (issue #374).
        if state.balance < channel.balance {
            return Err(Error::StaleState);
        }
        channel.nonce_window.consume(&env, state.nonce)?;

        channel.nonce = channel.nonce.max(state.nonce);
        channel.balance = state.balance;
        channel.phase = ChannelPhase::Disputed;
        channel.disputed_at = env.ledger().sequence();
        // A fresh dispute resets the late-counter-proof extension budget (#431).
        channel.dispute_extensions = 0;

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        DisputeEvent {
            channel_id,
            nonce: state.nonce,
            balance: state.balance,
            disputed_at: channel.disputed_at,
        }
        .publish(&env);

        Ok(())
    }

    /// Submit a newer signed state as counter-evidence during an active
    /// dispute. Only valid while the dispute window is open; each accepted
    /// state re-arms the window from the current ledger. The sender (or
    /// anyone holding a sender-signed state) uses this to prove a newer
    /// balance than the one the disputed close recorded.
    pub fn submit_counter_evidence(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
    ) -> Result<(), Error> {
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Disputed {
            return Err(Error::ChannelNotOpen);
        }

        crate::dispute::ensure_window_open(&env, channel.disputed_at, channel.challenge_period)?;

        Self::verify_state_signature(&env, &channel, &state, &signature)?;

        if state.balance < 0
            || state
                .balance
                .checked_add(htlc::reserved(&env, channel_id))
                .and_then(|committed| committed.checked_add(hashlock::reserved(&env, channel_id)))
                .is_none_or(|committed| committed > channel.amount)
        {
            return Err(Error::ExceedsPayment);
        }
        // Counter-evidence must advance the balance, not regress it.
        if state.balance < channel.balance {
            return Err(Error::StaleState);
        }
        channel.nonce_window.consume(&env, state.nonce)?;

        channel.nonce = channel.nonce.max(state.nonce);
        channel.balance = state.balance;
        // A counter-proof landing in the final stretch of the window extends it
        // so the honest party has time to respond, up to a hard cap (#431).
        let (window_started, extensions) = crate::dispute::extend_window_on_late_counter_proof(
            &env,
            channel.disputed_at,
            channel.challenge_period,
            channel.dispute_extensions,
        )?;
        channel.disputed_at = window_started;
        channel.dispute_extensions = extensions;

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        StateUpdatedEvent {
            channel_id,
            nonce: state.nonce,
            balance: state.balance,
        }
        .publish(&env);

        Ok(())
    }

    /// Finalize a disputed channel once the dispute window has expired.
    ///
    /// Callable by anyone. Payouts follow the **last verified state** exactly:
    /// the receiver gets `channel.balance` and the sender is refunded
    /// `amount - balance`; nothing is minted or withheld.
    pub fn finalize_dispute(env: Env, channel_id: u64) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Disputed {
            return Err(Error::ChannelNotOpen);
        }

        crate::dispute::ensure_window_elapsed(&env, channel.disputed_at, channel.challenge_period)?;

        let token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;

        let gross_receiver_payout = channel.balance;
        let sender_refund = channel.amount - channel.balance;
        // A successful watchtower defense is paid out of the receiver's
        // recovery, never the sender's refund (issue #459).
        let (watchtower_reward, receiver_payout, watchtower_addr) =
            watchtower::take_reward(&env, channel_id, gross_receiver_payout)?;

        let contract_addr = env.current_contract_address();
        let tok = soroban_sdk::token::Client::new(&env, &token);
        if receiver_payout > 0 {
            tok.transfer(&contract_addr, &channel.receiver, &receiver_payout);
        }
        if sender_refund > 0 {
            tok.transfer(&contract_addr, &channel.sender, &sender_refund);
        }
        if watchtower_reward > 0 {
            if let Some(watchtower) = watchtower_addr {
                tok.transfer(&contract_addr, &watchtower, &watchtower_reward);
            }
        }

        channel.phase = ChannelPhase::Finalized;

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        DisputeFinalizedEvent {
            channel_id,
            receiver_payout,
            sender_refund,
        }
        .publish(&env);

        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Claim funds after the dispute window has expired.
    pub fn claim(env: Env, channel_id: u64) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Closed {
            return Err(Error::ChallengeActive);
        }

        let current_ledger = env.ledger().sequence();
        if current_ledger <= channel.closed_at + channel.challenge_period {
            return Err(Error::ChallengeActive);
        }

        let token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;

        let payout = channel.balance;

        if payout > 0 {
            let contract_addr = env.current_contract_address();
            soroban_sdk::token::Client::new(&env, &token).transfer(
                &contract_addr,
                &channel.receiver,
                &payout,
            );
        }

        channel.phase = ChannelPhase::Finalized;

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        ClaimEvent {
            channel_id,
            amount: payout,
            recipient: channel.receiver,
        }
        .publish(&env);

        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Reclaim escrowed funds for an expired channel.
    pub fn reclaim(env: Env, channel_id: u64) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Open {
            return Err(Error::ChannelAlreadyClosed);
        }

        let max_lifetime: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxChannelLifetime)
            .unwrap_or(DEFAULT_MAX_CHANNEL_LIFETIME);
        let current_ledger = env.ledger().sequence();
        if current_ledger <= channel.opened_at + max_lifetime {
            return Err(Error::ChannelNotOpen);
        }

        let token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)?;

        let refund = channel.amount - channel.balance;

        channel.phase = ChannelPhase::Finalized;

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        if refund > 0 {
            let contract_addr = env.current_contract_address();
            soroban_sdk::token::Client::new(&env, &token).transfer(
                &contract_addr,
                &channel.sender,
                &refund,
            );
        }

        accensa_common::reentrancy::ReentrancyGuard::release(&env);
        Ok(())
    }

    /// Read a channel record.
    pub fn get_channel(env: Env, channel_id: u64) -> Result<Channel, Error> {
        Self::get_channel_internal(&env, channel_id)
    }

    /// Read-only: the channel's current sliding-window nonce bitmap
    /// (issue #374). Useful for indexers reconstructing which nonces inside
    /// the live window have already been consumed.
    pub fn get_nonce_window(env: Env, channel_id: u64) -> Result<NonceWindow, Error> {
        Ok(Self::get_channel_internal(&env, channel_id)?.nonce_window)
    }

    /// Returns the total number of channels opened.
    pub fn get_channel_count(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::ChannelCount)
            .unwrap_or(0)
    }

    /// Returns the settlement token address.
    pub fn get_token(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(Error::NotInitialized)
    }

    /// Returns the default challenge period.
    pub fn get_default_challenge_period(_env: Env) -> u32 {
        DEFAULT_CHALLENGE_PERIOD
    }

    /// Returns the maximum allowed challenge period.
    pub fn get_max_challenge_period(_env: Env) -> u32 {
        MAX_CHALLENGE_PERIOD
    }

    /// Returns the maximum channel lifetime.
    pub fn get_max_channel_lifetime(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::MaxChannelLifetime)
            .unwrap_or(DEFAULT_MAX_CHANNEL_LIFETIME)
    }

    /// Sets or transfers the contract administrator.
    ///
    /// If an administrator has already been configured, this call requires
    /// authorization from the current administrator. If no administrator has
    /// been set yet, it requires authorization from `new_admin`.
    pub fn set_admin(env: Env, new_admin: Address) -> Result<(), Error> {
        if let Some(current_admin) = env.storage().instance().get::<_, Address>(&DataKey::Admin) {
            current_admin.require_auth();
        } else {
            new_admin.require_auth();
        }
        env.storage().instance().set(&DataKey::Admin, &new_admin);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);
        Ok(())
    }

    /// Returns the contract administrator, if configured.
    pub fn get_admin(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Admin)
    }

    /// Updates the maximum channel lifetime.
    ///
    /// Requires authorization from the configured administrator.
    /// Fails with [`Error::NotInitialized`] if no administrator is set.
    /// Fails with [`Error::InvalidAmount`] if `max_lifetime` is less than the default challenge period.
    pub fn set_max_channel_lifetime(env: Env, max_lifetime: u32) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();

        if max_lifetime < Self::get_default_challenge_period(env.clone()) {
            return Err(Error::InvalidAmount);
        }

        let previous_lifetime: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxChannelLifetime)
            .unwrap_or(DEFAULT_MAX_CHANNEL_LIFETIME);

        env.storage()
            .instance()
            .set(&DataKey::MaxChannelLifetime, &max_lifetime);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        MaxLifetimeUpdatedEvent {
            admin,
            previous_lifetime,
            new_lifetime: max_lifetime,
        }
        .publish(&env);

        Ok(())
    }

    // ── Cooperative mutual close (issue #412) ────────────────────────────

    /// Register (or replace) the receiver's Ed25519 key for `channel_id`.
    /// Must be authorized by the channel's receiver. See [`close`].
    pub fn register_receiver_key(
        env: Env,
        channel_id: u64,
        receiver_pubkey: BytesN<32>,
    ) -> Result<(), Error> {
        close::register_receiver_key(&env, channel_id, receiver_pubkey)
    }

    /// The receiver's registered Ed25519 key for `channel_id`, if any.
    pub fn get_receiver_key(env: Env, channel_id: u64) -> Option<BytesN<32>> {
        close::receiver_key(&env, channel_id)
    }

    /// Settle a channel instantly with a final balance distribution signed
    /// by both the sender (`sig_a`) and the receiver (`sig_b`). Skips the
    /// challenge window, pays both parties and deletes the channel record.
    pub fn mutual_close(
        env: Env,
        final_state: MutualCloseState,
        sig_a: BytesN<64>,
        sig_b: BytesN<64>,
    ) -> Result<(), Error> {
        close::mutual_close(&env, final_state, sig_a, sig_b)
    }

    // ── Multi-asset channels (issue #423) ────────────────────────────────

    /// Open a channel escrowing several tokens at once. `deposits` maps each
    /// token address to the amount `sender` locks in it (1..=`MAX_ASSETS`
    /// tokens, every amount positive). See [`multi_asset`].
    pub fn open_multi_asset_channel(
        env: Env,
        sender: Address,
        receiver: Address,
        sender_pubkey: BytesN<32>,
        deposits: Map<Address, i128>,
        challenge_period: u32,
    ) -> Result<u64, Error> {
        multi_asset::open(
            &env,
            sender,
            receiver,
            sender_pubkey,
            deposits,
            challenge_period,
        )
    }

    /// Submit a newer sender-signed multi-asset state, while the channel is
    /// open or during the post-close challenge window.
    pub fn update_multi_asset_state(
        env: Env,
        channel_id: u64,
        state: MultiAssetState,
        signature: BytesN<64>,
    ) -> Result<(), Error> {
        multi_asset::update(&env, channel_id, state, signature)
    }

    /// Close a multi-asset channel with a signed state and start the
    /// challenge window.
    pub fn close_multi_asset_channel(
        env: Env,
        channel_id: u64,
        state: MultiAssetState,
        signature: BytesN<64>,
    ) -> Result<(), Error> {
        multi_asset::close(&env, channel_id, state, signature)
    }

    /// Settle every asset of a multi-asset channel in one atomic call.
    pub fn settle_multi_asset_channel(env: Env, channel_id: u64) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;
        let res = multi_asset::settle(&env, channel_id);
        if res.is_ok() {
            accensa_common::reentrancy::ReentrancyGuard::release(&env);
        }
        res
    }

    /// Read a multi-asset channel record.
    pub fn get_multi_asset_channel(env: Env, channel_id: u64) -> Result<MultiAssetChannel, Error> {
        multi_asset::get(&env, channel_id)
    }

    // ── Virtual multi-hop HTLCs (issue #458) ─────────────────────────────

    /// Lock `amount` of the channel's free escrow against `hash_lock`,
    /// expiring at `timeout_ledger`. `parent` optionally links this hop to an
    /// upstream hop that must expire strictly later. Returns the new
    /// `htlc_id`. Sender-authorized. See [`htlc`].
    pub fn add_htlc(
        env: Env,
        channel_id: u64,
        hash_lock: BytesN<32>,
        amount: i128,
        timeout_ledger: u32,
        parent: Option<htlc::HtlcRef>,
    ) -> Result<u64, Error> {
        htlc::add(&env, channel_id, hash_lock, amount, timeout_ledger, parent)
    }

    /// Resolve a pending hop with `preimage`, crediting the receiver's
    /// balance. Permissionless. See [`htlc`].
    pub fn resolve_htlc(
        env: Env,
        channel_id: u64,
        htlc_id: u64,
        preimage: Bytes,
    ) -> Result<(), Error> {
        htlc::resolve(&env, channel_id, htlc_id, preimage)
    }

    /// Refund a timed-out hop back to the sender's free escrow.
    /// Permissionless once `timeout_ledger` has passed. See [`htlc`].
    pub fn refund_htlc(env: Env, channel_id: u64, htlc_id: u64) -> Result<(), Error> {
        accensa_common::reentrancy::ReentrancyGuard::acquire(&env)?;
        let res = htlc::refund(&env, channel_id, htlc_id);
        if res.is_ok() {
            accensa_common::reentrancy::ReentrancyGuard::release(&env);
        }
        res
    }

    /// Read a single HTLC hop.
    pub fn get_htlc(env: Env, channel_id: u64, htlc_id: u64) -> Result<htlc::Htlc, Error> {
        htlc::get(&env, channel_id, htlc_id)
    }

    /// Read-only: total escrow currently reserved by a channel's pending
    /// HTLCs.
    pub fn get_htlc_reserved(env: Env, channel_id: u64) -> i128 {
        htlc::reserved(&env, channel_id)
    }

    // ── Hashlock pre-image reveal payments (issue #488) ─────────────────

    /// Lock `amount` of the channel's free escrow against `hashlock`
    /// (`sha256` of the preimage), Lightning-invoice style. Sender-authorized;
    /// returns the new `payment_id`. See [`hashlock`].
    pub fn add_hashlock_payment(
        env: Env,
        channel_id: u64,
        hashlock: BytesN<32>,
        amount: i128,
    ) -> Result<u64, Error> {
        hashlock::add(&env, channel_id, hashlock, amount)
    }

    /// Reveal `preimage` for a pending hashlock payment. Verifies
    /// `sha256(preimage) == hashlock`, releases the reservation and credits
    /// the receiver's balance. Permissionless. See [`hashlock`].
    pub fn reveal_preimage(
        env: Env,
        channel_id: u64,
        payment_id: u64,
        preimage: Bytes,
    ) -> Result<i128, Error> {
        hashlock::resolve_payment(&env, channel_id, payment_id, &preimage)
    }

    /// Close the channel with the sender's signed final state while settling
    /// a hashlock payment in the same call: the receiver supplies the
    /// `payment_id` and its `preimage`, both are verified, and the receiver's
    /// payout becomes `state.balance + amount` before the challenge window
    /// starts. See [`hashlock`].
    pub fn close_channel_with_preimage(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
        payment_id: u64,
        preimage: Bytes,
    ) -> Result<(), Error> {
        let mut channel = Self::get_channel_internal(&env, channel_id)?;

        if channel.phase != ChannelPhase::Open {
            return Err(Error::ChannelNotOpen);
        }

        let max_lifetime: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxChannelLifetime)
            .unwrap_or(DEFAULT_MAX_CHANNEL_LIFETIME);
        if env.ledger().sequence() > channel.opened_at + max_lifetime {
            return Err(Error::ChannelExpired);
        }

        Self::verify_state_signature(&env, &channel, &state, &signature)?;

        if state.balance < 0
            || state
                .balance
                .checked_add(htlc::reserved(&env, channel_id))
                .and_then(|committed| committed.checked_add(hashlock::reserved(&env, channel_id)))
                .is_none_or(|committed| committed > channel.amount)
        {
            return Err(Error::ExceedsPayment);
        }

        // Reveal the invoice before recording the close: verification and
        // credit happen exactly as in `reveal_preimage`, and the released
        // reservation is what keeps the ceiling check above exact. The
        // receiver's final entitlement is the signed balance **plus** the
        // just-revealed payment.
        let revealed = hashlock::resolve_for_close(&env, channel_id, payment_id, &preimage)?;
        let final_receiver_balance = state
            .balance
            .checked_add(revealed)
            .ok_or(Error::ExceedsPayment)?;

        let _ = channel.nonce_window.consume(&env, state.nonce);
        channel.nonce = channel.nonce.max(state.nonce);
        channel.balance = final_receiver_balance;
        channel.phase = ChannelPhase::Closed;
        channel.closed_at = env.ledger().sequence();

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), &channel);
        extend_instance_ttl(&env, TTL_THRESHOLD, TTL_EXTEND);

        ChannelClosedEvent {
            channel_id,
            balance: final_receiver_balance,
            closed_at: channel.closed_at,
        }
        .publish(&env);

        Ok(())
    }

    /// Read a single hashlock payment.
    pub fn get_hashlock_payment(
        env: Env,
        channel_id: u64,
        payment_id: u64,
    ) -> Result<hashlock::HashlockPayment, Error> {
        hashlock::get(&env, channel_id, payment_id)
    }

    /// Read-only: total escrow currently reserved by a channel's pending
    /// hashlock payments.
    pub fn get_hashlock_reserved(env: Env, channel_id: u64) -> i128 {
        hashlock::reserved(&env, channel_id)
    }

    /// Read-only: the receiver's committed balance plus every pending
    /// reservation (HTLC hops and hashlock payments) — the figure every
    /// escrow ceiling check bounds.
    pub fn get_reserved_escrow(env: Env, channel_id: u64) -> Result<i128, Error> {
        let channel = Self::get_channel_internal(&env, channel_id)?;
        channel
            .balance
            .checked_add(htlc::reserved(&env, channel_id))
            .and_then(|b| b.checked_add(hashlock::reserved(&env, channel_id)))
            .ok_or(Error::MathOverflow)
    }

    // ── Channel splicing (issue #460) ────────────────────────────────────

    /// Add `amount` of new funds to an open channel's capacity. Requires both
    /// the sender's and the receiver's authorization. See [`splice`].
    pub fn splice_in(env: Env, channel_id: u64, amount: i128) -> Result<(), Error> {
        splice::splice_in(&env, channel_id, amount)
    }

    /// Withdraw `amount` of the sender's free escrow from an open channel.
    /// Requires both the sender's and the receiver's authorization.
    /// See [`splice`].
    pub fn splice_out(env: Env, channel_id: u64, amount: i128) -> Result<(), Error> {
        splice::splice_out(&env, channel_id, amount)
    }

    /// Read-only: the sender's uncommitted escrow (capacity minus the
    /// receiver's balance and any pending HTLC reservations).
    pub fn get_channel_free_balance(env: Env, channel_id: u64) -> Result<i128, Error> {
        let channel = Self::get_channel_internal(&env, channel_id)?;
        splice::free_balance(&env, channel_id, &channel)
    }

    // ── Watchtower reward bounties (issue #459) ──────────────────────────

    /// Configure the bounty paid to a watchtower for a successful
    /// counter-proof on `channel_id`. Receiver-authorized; capped at
    /// [`watchtower::MAX_REWARD_BPS`]. See [`watchtower`].
    pub fn set_watchtower_bounty(env: Env, channel_id: u64, reward_bps: u32) -> Result<(), Error> {
        watchtower::set_bounty(&env, channel_id, reward_bps)
    }

    /// Read-only: the configured watchtower reward for `channel_id`, in basis
    /// points (`0` if unset).
    pub fn get_watchtower_bounty(env: Env, channel_id: u64) -> u32 {
        watchtower::reward_bps(&env, channel_id)
    }

    /// Submit sender-signed counter-evidence during an active dispute *as a
    /// watchtower*, recording `watchtower` as the channel's defender so it is
    /// paid the configured bounty at settlement. See [`watchtower`].
    pub fn watchtower_counter_evidence(
        env: Env,
        channel_id: u64,
        state: StateUpdate,
        signature: BytesN<64>,
        watchtower: Address,
    ) -> Result<(), Error> {
        watchtower.require_auth();
        Self::submit_counter_evidence(env.clone(), channel_id, state, signature)?;
        watchtower::record(&env, channel_id, watchtower);
        Ok(())
    }

    // ── Internal helpers ─────────────────────────────────────────────────

    fn get_channel_internal(env: &Env, channel_id: u64) -> Result<Channel, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Channel(channel_id))
            .ok_or(Error::ChannelNotFound)
    }

    /// Verify that `signature` is a valid Ed25519 signature of the state's
    /// canonical representation by the channel's sender.
    ///
    /// On Soroban, `ed25519_verify` traps (transaction fails) if the
    /// signature is invalid — there is no boolean return. An invalid
    /// signature therefore aborts the transaction before any state changes
    /// are committed, which is the correct rejection behaviour for a state
    /// channel: the stale or forged state is never recorded.
    fn verify_state_signature(
        env: &Env,
        channel: &Channel,
        state: &StateUpdate,
        signature: &BytesN<64>,
    ) -> Result<(), Error> {
        let payload = Self::state_payload(env, channel, state);
        env.crypto()
            .ed25519_verify(&channel.sender_pubkey, &payload, signature);
        Ok(())
    }

    /// Verify that `signature` is a valid Ed25519 signature by the delegated
    /// ephemeral key authorized by `certificate`.
    fn verify_delegated_state_signature(
        env: &Env,
        channel: &Channel,
        channel_id: u64,
        state: &StateUpdate,
        signature: &BytesN<64>,
        certificate: &DelegationCertificate,
        cert_signature: &BytesN<64>,
    ) -> Result<(), Error> {
        let payload = Self::state_payload(env, channel, state);
        certificate.verify_delegated_state_signature(
            env,
            cert_signature,
            &channel.sender_pubkey,
            channel_id,
            &payload,
            signature,
        )
    }

    /// Shared helper encapsulating channel phase validation, balance checks,
    /// nonce window consumption, storage update, and event emission.
    fn apply_state_update(
        env: &Env,
        channel_id: u64,
        channel: &mut Channel,
        state: &StateUpdate,
    ) -> Result<(), Error> {
        if channel.phase != ChannelPhase::Open {
            return Err(Error::ChannelNotOpen);
        }

        if state.balance < 0
            || state
                .balance
                .checked_add(htlc::reserved(env, channel_id))
                .and_then(|committed| committed.checked_add(hashlock::reserved(env, channel_id)))
                .is_none_or(|committed| committed > channel.amount)
        {
            return Err(Error::ExceedsPayment);
        }
        // The receiver's entitlement may only grow: a signed state that
        // regresses the balance is stale even when its nonce is fresh.
        if state.balance < channel.balance {
            return Err(Error::StaleState);
        }
        // Consume the nonce in the sliding window; a replay or a nonce that
        // already slid out of range is rejected here (issue #374).
        channel.nonce_window.consume(env, state.nonce)?;

        channel.nonce = channel.nonce.max(state.nonce);
        channel.balance = state.balance;

        env.storage()
            .instance()
            .set(&DataKey::Channel(channel_id), channel);
        extend_instance_ttl(env, TTL_THRESHOLD, TTL_EXTEND);

        StateUpdatedEvent {
            channel_id,
            nonce: state.nonce,
            balance: state.balance,
        }
        .publish(env);

        Ok(())
    }

    /// Build the canonical byte representation of a state update for signing.
    ///
    /// The payload is domain-separated by the channel id: signatures from an
    /// earlier closed channel lifecycle cannot be replayed on a newly opened
    /// channel, even when the parties and balances are identical.
    fn state_payload(env: &Env, channel: &Channel, state: &StateUpdate) -> Bytes {
        let mut buf = Bytes::new(env);
        // Sender public key (32 bytes)
        buf.extend_from_slice(&channel.sender_pubkey.to_array());
        // Channel id (8 bytes, big-endian): binds the signature to this channel
        buf.extend_from_slice(&channel.nonce_window.channel_id.to_be_bytes());
        // Nonce (8 bytes, big-endian)
        buf.extend_from_slice(&state.nonce.to_be_bytes());
        // Balance (16 bytes, big-endian i128)
        buf.extend_from_slice(&state.balance.to_be_bytes());
        buf
    }

    /// Implement Zero-Knowledge Commitment Verification for State-Channel Off-Chain Settlements
    pub fn verify_zk_commitment(
        env: Env,
        channel_id: u64,
        commitment: BytesN<32>,
        value: i128,
        blinding_factor: BytesN<32>,
    ) -> Result<(), Error> {
        let channel = Self::get_channel_internal(&env, channel_id)?;
        if channel.phase != ChannelPhase::Open && channel.phase != ChannelPhase::Disputed {
            return Err(Error::ChannelNotOpen);
        }

        // Proper cryptographic commitment verification
        // C = H(value || blinding_factor)
        let mut payload = soroban_sdk::Bytes::new(&env);
        payload.append(&value.to_xdr(&env));
        payload.append(&blinding_factor.into());
        let expected_hash: BytesN<32> = env.crypto().sha256(&payload).into();

        if expected_hash != commitment {
            return Err(Error::InvalidSignature);
        }

        // Range proof checks: ensure the value is within a valid range
        if value < 0 || value > channel.balance {
            return Err(Error::InvalidAmount);
        }

        Ok(())
    }
}
pub mod close;
pub mod crypto;
pub mod delegation;
pub mod dispute;
pub mod hashlock;
pub mod htlc;
pub mod multi_asset;
pub mod nonce;
pub mod splice;
pub mod subchannel;
pub mod watchtower;

pub use delegation::DelegationCertificate;

/// HTLC parameters for cross-chain swaps.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HtlcAdapter {
    pub hash_lock: BytesN<32>,
    pub time_lock: u64,
    pub amount: i128,
}
