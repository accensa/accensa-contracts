//! Watchtower reward bounty tests (issue #459).

extern crate std;

use super::*;
use ed25519_dalek::{Signer, SigningKey};
use soroban_sdk::{
    testutils::{storage::Persistent as _, Address as _, Events as _, Ledger},
    token::{StellarAssetClient, TokenClient},
    Address, BytesN, Env, Event, InvokeError,
};

struct Setup {
    env: Env,
    client: StateChannelClient<'static>,
    token: Address,
    sender: Address,
    receiver: Address,
    sk: SigningKey,
    pk: BytesN<32>,
}

fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let sender = Address::generate(&env);
    let receiver = Address::generate(&env);
    let sk = SigningKey::from_bytes(&[1u8; 32]);
    let pk = BytesN::from_array(&env, &sk.verifying_key().to_bytes());

    let token = env.register_stellar_asset_contract_v2(admin).address();
    let contract = env.register(StateChannel, ());
    let client = StateChannelClient::new(&env, &contract);
    client.initialize(&token);
    StellarAssetClient::new(&env, &token).mint(&sender, &1_000_000);

    Setup {
        env,
        client,
        token,
        sender,
        receiver,
        sk,
        pk,
    }
}

impl Setup {
    fn sign(&self, channel_id: u64, nonce: u64, balance: i128) -> BytesN<64> {
        let mut msg = [0u8; 64];
        msg[..32].copy_from_slice(&self.pk.to_array());
        msg[32..40].copy_from_slice(&channel_id.to_be_bytes());
        msg[40..48].copy_from_slice(&nonce.to_be_bytes());
        msg[48..64].copy_from_slice(&balance.to_be_bytes());
        BytesN::from_array(&self.env, &self.sk.sign(&msg).to_bytes())
    }

    fn state(&self, nonce: u64, balance: i128) -> StateUpdate {
        StateUpdate { nonce, balance }
    }

    fn open(&self, amount: i128, challenge: u32) -> u64 {
        self.client
            .open_channel(&self.sender, &self.receiver, &self.pk, &amount, &challenge)
    }

    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }
}

/// A watchtower that files the winning counter-evidence earns its bounty out of
/// the receiver's recovery, leaving the escrow balanced.
#[test]
fn watchtower_is_paid_from_recovered_balance() {
    let s = setup();
    let channel_id = s.open(1_000, 100);
    let watchtower = Address::generate(&s.env);

    // 10% bounty, posted by the receiver.
    s.client.set_watchtower_bounty(&channel_id, &1_000);

    // Sender closes with a stale (low) balance.
    let s1 = s.state(1, 100);
    s.client
        .close_channel(&channel_id, &s1, &s.sign(channel_id, 1, 100));
    // Receiver disputes with a newer balance.
    let s2 = s.state(2, 300);
    s.client
        .dispute(&channel_id, &s2, &s.sign(channel_id, 2, 300));

    // Watchtower submits the newest state on the receiver's behalf.
    let s3 = s.state(3, 500);
    s.client.watchtower_counter_evidence(
        &channel_id,
        &s3,
        &s.sign(channel_id, 3, 500),
        &watchtower,
    );

    // Finalize once the dispute window elapses.
    s.env.ledger().set_sequence_number(101);
    s.client.finalize_dispute(&channel_id);

    // reward = 10% of 500 = 50; receiver keeps 450; sender refunds 500.
    assert_eq!(s.balance(&watchtower), 50);
    assert_eq!(s.balance(&s.receiver), 450);
    assert_eq!(s.balance(&s.sender), 1_000_000 - 1_000 + 500);
    assert_eq!(
        s.client.get_channel(&channel_id).phase,
        ChannelPhase::Finalized
    );
}

#[test]
fn watchtower_counter_evidence_resets_dispute_window_and_rejects_bad_signature() {
    let s = setup();
    let channel_id = s.open(1_000, 100);
    let watchtower = Address::generate(&s.env);
    s.client.set_watchtower_bounty(&channel_id, &1_000);

    let closed = s.state(1, 100);
    s.client
        .close_channel(&channel_id, &closed, &s.sign(channel_id, 1, 100));
    let disputed = s.state(2, 300);
    s.client
        .dispute(&channel_id, &disputed, &s.sign(channel_id, 2, 300));

    // Land in the final stretch of the window (deadline 100, <50 ledgers
    // left) so the accepted counter-proof re-arms it by 50 ledgers.
    s.env.ledger().set_sequence_number(60);
    let fresher = s.state(3, 500);
    assert_eq!(
        s.client.try_watchtower_counter_evidence(
            &channel_id,
            &fresher,
            &s.sign(channel_id, 3, 501),
            &watchtower,
        ),
        Err(Err(InvokeError::Abort))
    );
    let after_rejection = s.client.get_channel(&channel_id);
    assert_eq!(after_rejection.disputed_at, 0);
    assert_eq!(after_rejection.nonce, 2);

    s.client.watchtower_counter_evidence(
        &channel_id,
        &fresher,
        &s.sign(channel_id, 3, 500),
        &watchtower,
    );
    let accepted = s.client.get_channel(&channel_id);
    assert_eq!(accepted.phase, ChannelPhase::Disputed);
    assert_eq!(accepted.disputed_at, 50);
    assert_eq!(accepted.nonce, 3);
    let bounty: crate::watchtower::WatchtowerBounty = s.env.as_contract(&s.client.address, || {
        s.env
            .storage()
            .persistent()
            .get(&DataKey::Bounty(channel_id))
            .unwrap()
    });
    assert_eq!(bounty.watchtower, Some(watchtower));
}

/// Without a recorded watchtower the receiver keeps the whole payout, exactly
/// as before the bounty feature existed.
#[test]
fn bounty_without_watchtower_pays_receiver_in_full() {
    let s = setup();
    let channel_id = s.open(1_000, 100);
    s.client.set_watchtower_bounty(&channel_id, &1_000);

    let s1 = s.state(1, 100);
    s.client
        .close_channel(&channel_id, &s1, &s.sign(channel_id, 1, 100));
    let s2 = s.state(2, 400);
    s.client
        .dispute(&channel_id, &s2, &s.sign(channel_id, 2, 400));

    s.env.ledger().set_sequence_number(101);
    s.client.finalize_dispute(&channel_id);

    assert_eq!(s.balance(&s.receiver), 400);
    assert_eq!(s.balance(&s.sender), 1_000_000 - 1_000 + 600);
}

/// Each channel's bounty is its own persistent entry, kept alive for the
/// channel TTL, and none of them sits in the instance entry every call loads.
#[test]
fn bounties_live_outside_the_instance_one_entry_per_channel() {
    let s = setup();
    let first = s.open(1_000, 100);
    let second = s.open(2_000, 100);
    s.client.set_watchtower_bounty(&first, &500);
    s.client.set_watchtower_bounty(&second, &1_500);

    assert_eq!(s.client.get_watchtower_bounty(&first), 500);
    assert_eq!(s.client.get_watchtower_bounty(&second), 1_500);
    s.env.as_contract(&s.client.address, || {
        for (id, bps) in [(first, 500), (second, 1_500)] {
            let key = DataKey::Bounty(id);
            assert!(!s.env.storage().instance().has(&key));
            let stored: Option<crate::watchtower::WatchtowerBounty> =
                s.env.storage().persistent().get(&key);
            assert_eq!(stored.map(|b| b.reward_bps), Some(bps));
            assert_eq!(
                s.env.storage().persistent().get_ttl(&key),
                crate::TTL_EXTEND
            );
        }
    });
}

#[test]
fn bounty_is_capped() {
    let s = setup();
    let channel_id = s.open(1_000, 100);
    assert_eq!(s.client.get_watchtower_bounty(&channel_id), 0);
    s.client.set_watchtower_bounty(&channel_id, &2_000);
    assert_eq!(s.client.get_watchtower_bounty(&channel_id), 2_000);

    let over = s.client.try_set_watchtower_bounty(&channel_id, &2_001);
    assert_eq!(over, Err(Ok(Error::InvalidRatio)));
}

#[test]
fn bounty_set_and_reset_events_assert_exact_shape() {
    let s = setup();
    let contract = s.client.address.clone();
    let channel_id = s.open(1_000, 100);

    // Initial bounty set
    s.client.set_watchtower_bounty(&channel_id, &1_000);
    let events = s.env.events().all().filter_by_contract(&contract);
    let expected_set = crate::watchtower::WatchtowerBountySetEvent {
        channel_id,
        reward_bps: 1_000,
    };
    assert_eq!(
        events.events().last().unwrap(),
        &expected_set.to_xdr(&s.env, &contract)
    );

    // Verify storage under Bounty key matches
    let stored_initial: Option<crate::watchtower::WatchtowerBounty> =
        s.env.as_contract(&contract, || {
            s.env
                .storage()
                .persistent()
                .get(&DataKey::Bounty(channel_id))
        });
    assert_eq!(
        stored_initial,
        Some(crate::watchtower::WatchtowerBounty {
            reward_bps: 1_000,
            watchtower: None,
        })
    );

    // Overwrite bounty with a new value
    s.client.set_watchtower_bounty(&channel_id, &1_500);
    let events_reset = s.env.events().all().filter_by_contract(&contract);
    let expected_reset = crate::watchtower::WatchtowerBountySetEvent {
        channel_id,
        reward_bps: 1_500,
    };
    assert_eq!(
        events_reset.events().last().unwrap(),
        &expected_reset.to_xdr(&s.env, &contract)
    );

    let stored_reset: Option<crate::watchtower::WatchtowerBounty> =
        s.env.as_contract(&contract, || {
            s.env
                .storage()
                .persistent()
                .get(&DataKey::Bounty(channel_id))
        });
    assert_eq!(
        stored_reset,
        Some(crate::watchtower::WatchtowerBounty {
            reward_bps: 1_500,
            watchtower: None,
        })
    );
}

#[test]
fn watchtower_reward_event_matches_balance_and_pins_bounty_key_lifecycle() {
    let s = setup();
    let contract = s.client.address.clone();
    let channel_id = s.open(1_000, 100);
    let watchtower = Address::generate(&s.env);

    // Set 10% bounty
    s.client.set_watchtower_bounty(&channel_id, &1_000);

    // Before counter-evidence, watchtower is None in storage
    let stored_before: Option<crate::watchtower::WatchtowerBounty> =
        s.env.as_contract(&contract, || {
            s.env
                .storage()
                .persistent()
                .get(&DataKey::Bounty(channel_id))
        });
    assert_eq!(
        stored_before,
        Some(crate::watchtower::WatchtowerBounty {
            reward_bps: 1_000,
            watchtower: None,
        })
    );

    // Channel transitions: close, dispute, then watchtower counter-evidence
    let s1 = s.state(1, 100);
    s.client
        .close_channel(&channel_id, &s1, &s.sign(channel_id, 1, 100));
    let s2 = s.state(2, 300);
    s.client
        .dispute(&channel_id, &s2, &s.sign(channel_id, 2, 300));

    let s3 = s.state(3, 500);
    s.client.watchtower_counter_evidence(
        &channel_id,
        &s3,
        &s.sign(channel_id, 3, 500),
        &watchtower,
    );

    // After counter-evidence accepted, watchtower field is recorded in storage
    let stored_after_counter: Option<crate::watchtower::WatchtowerBounty> =
        s.env.as_contract(&contract, || {
            s.env
                .storage()
                .persistent()
                .get(&DataKey::Bounty(channel_id))
        });
    assert_eq!(
        stored_after_counter,
        Some(crate::watchtower::WatchtowerBounty {
            reward_bps: 1_000,
            watchtower: Some(watchtower.clone()),
        })
    );

    let watchtower_bal_before = s.balance(&watchtower);
    assert_eq!(watchtower_bal_before, 0);

    // Finalize dispute and payout
    s.env.ledger().set_sequence_number(101);
    s.client.finalize_dispute(&channel_id);

    // Assert WatchtowerRewardEvent was emitted with exact payload
    let events = s.env.events().all().filter_by_contract(&contract);
    let expected_reward = crate::watchtower::WatchtowerRewardEvent {
        channel_id,
        watchtower: watchtower.clone(),
        reward: 50,
    };
    let reward_xdr = expected_reward.to_xdr(&s.env, &contract);
    assert!(
        events.events().iter().any(|e| e == &reward_xdr),
        "WatchtowerRewardEvent was not emitted with expected payload"
    );

    // Tie event reward amount to token transfer observed on token client
    let watchtower_bal_after = s.balance(&watchtower);
    assert_eq!(watchtower_bal_after, 50);
    assert_eq!(
        watchtower_bal_after - watchtower_bal_before,
        expected_reward.reward
    );

    // Post-payment state under Bounty key: watchtower is cleared to None (one-shot), reward_bps preserved
    let stored_post_payment: Option<crate::watchtower::WatchtowerBounty> =
        s.env.as_contract(&contract, || {
            s.env
                .storage()
                .persistent()
                .get(&DataKey::Bounty(channel_id))
        });
    assert_eq!(
        stored_post_payment,
        Some(crate::watchtower::WatchtowerBounty {
            reward_bps: 1_000,
            watchtower: None,
        })
    );
}

/// A bounty can still be set on a closed channel while the receiver can dispute
/// it, and no longer once the window has passed.
#[test]
fn bounty_on_a_closed_channel_needs_an_open_dispute_window() {
    let s = setup();
    let channel_id = s.open(1_000, 100);
    let s1 = s.state(1, 100);
    s.client
        .close_channel(&channel_id, &s1, &s.sign(channel_id, 1, 100));

    s.client.set_watchtower_bounty(&channel_id, &500);
    assert_eq!(s.client.get_watchtower_bounty(&channel_id), 500);

    s.env.ledger().with_mut(|l| l.sequence_number += 101);
    assert_eq!(
        s.client.try_set_watchtower_bounty(&channel_id, &1_000),
        Err(Ok(Error::ChallengeExpired))
    );
    assert_eq!(s.client.get_watchtower_bounty(&channel_id), 500);
}
