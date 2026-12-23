#![cfg(test)]

use crate::{chainlink::RoundData, ChainlinkConsumer, ChainlinkConsumerClient, Error};
use soroban_sdk::{
    testutils::{
        Address as _, AuthorizedFunction, AuthorizedInvocation, Ledger, MockAuth, MockAuthInvoke,
    },
    Address, BytesN, Env, IntoVal, Symbol,
};

fn setup() -> (Env, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 1000);
    let admin = Address::generate(&env);
    let id = env.register(ChainlinkConsumer, ());
    ChainlinkConsumerClient::new(&env, &id).initialize(&admin);
    (env, id, admin)
}

/// Calls `initialize(admin)` with only `signer`'s authorization available.
fn initialize_signed_by(env: &Env, id: &Address, admin: &Address, signer: &Address) -> bool {
    env.mock_auths(&[MockAuth {
        address: signer,
        invoke: &MockAuthInvoke {
            contract: id,
            fn_name: "initialize",
            args: (admin.clone(),).into_val(env),
            sub_invokes: &[],
        },
    }]);
    ChainlinkConsumerClient::new(env, id)
        .try_initialize(admin)
        .is_ok()
}

#[test]
fn initialize_without_the_admins_authorization_is_refused() {
    let env = Env::default();
    let id = env.register(ChainlinkConsumer, ());
    let admin = Address::generate(&env);
    let claimant = Address::generate(&env);
    let client = ChainlinkConsumerClient::new(&env, &id);

    // No signature at all, then someone else's: neither binds the admin.
    assert!(client.try_initialize(&admin).is_err());
    assert!(!initialize_signed_by(&env, &id, &admin, &claimant));
    assert_eq!(client.get_admin(), None);

    // With the admin's own signature the binding goes through.
    assert!(initialize_signed_by(&env, &id, &admin, &admin));
    assert_eq!(
        env.auths(),
        [(
            admin.clone(),
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    id.clone(),
                    Symbol::new(&env, "initialize"),
                    (admin.clone(),).into_val(&env),
                )),
                sub_invocations: [].into(),
            }
        )]
    );
    assert_eq!(client.get_admin(), Some(admin));
}

fn round(round_id: u64, answer: i128, updated_at: u32) -> RoundData {
    RoundData {
        round_id,
        answer,
        started_at: updated_at,
        updated_at,
        answered_in_round: round_id,
    }
}

#[test]
fn fresh_price_accepted() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    c.set_round_data(&round(1, 100_000_000, env.ledger().sequence()));
    assert_eq!(c.latest_answer(&3_600), 100_000_000);
    assert_eq!(
        c.get_price(&BytesN::from_array(&env, &[1; 32])),
        100_000_000
    );
}

#[test]
fn stale_price_rejected() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    c.set_round_data(&round(1, 100, env.ledger().sequence()));
    env.ledger().with_mut(|l| l.sequence_number += 10_000);
    assert_eq!(c.try_latest_answer(&100), Err(Ok(Error::StalePrice)));
}

#[test]
fn incomplete_round_rejected() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    // answered_in_round < round_id
    let bad = RoundData {
        round_id: 2,
        answer: 50,
        started_at: 1,
        updated_at: 1,
        answered_in_round: 1,
    };
    assert_eq!(c.try_set_round_data(&bad), Err(Ok(Error::IncompleteRound)));
    // zero updated_at
    let bad = RoundData {
        round_id: 1,
        answer: 50,
        started_at: 0,
        updated_at: 0,
        answered_in_round: 1,
    };
    assert_eq!(c.try_set_round_data(&bad), Err(Ok(Error::IncompleteRound)));
    // non-positive answer
    assert_eq!(
        c.try_set_round_data(&round(1, 0, 1)),
        Err(Ok(Error::IncompleteRound))
    );
    assert_eq!(
        c.try_set_round_data(&round(1, -5, 1)),
        Err(Ok(Error::IncompleteRound))
    );
}

#[test]
fn empty_feed_fails_closed() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    assert_eq!(c.try_latest_answer(&0), Err(Ok(Error::NoData)));
    assert_eq!(
        c.try_get_price(&BytesN::from_array(&env, &[0; 32])),
        Err(Ok(Error::NoData))
    );
    assert_eq!(
        c.get_last_update_ledger(&BytesN::from_array(&env, &[0; 32])),
        0
    );
}

#[test]
fn monotonic_round_ids_enforced() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    c.set_round_data(&round(2, 10, env.ledger().sequence()));
    assert_eq!(
        c.try_set_round_data(&round(2, 11, env.ledger().sequence())),
        Err(Ok(Error::StaleRoundId))
    );
    assert_eq!(
        c.try_set_round_data(&round(1, 11, env.ledger().sequence())),
        Err(Ok(Error::StaleRoundId))
    );
}

/// A round stamped at the current ledger is accepted; a round dated even one
/// ledger in the future is rejected on write, so a future-dated answer can
/// never be stored and then read as perpetually fresh (#1135).
#[test]
fn future_dated_round_rejected_on_write() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    let now = env.ledger().sequence();

    // At the current ledger: accepted, and stored verbatim.
    c.set_round_data(&round(1, 100, now));
    assert_eq!(c.get_round_data(&1).updated_at, now);

    // One ledger in the future: rejected, nothing stored.
    assert_eq!(
        c.try_set_round_data(&round(2, 100, now + 1)),
        Err(Ok(Error::FutureRound))
    );
    assert_eq!(c.try_get_round_data(&2), Err(Ok(Error::NoData)));
}

#[test]
fn stored_rounds_are_returned_verbatim_by_get_and_latest() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);

    let first = round(1, 100_000_000, env.ledger().sequence());
    c.set_round_data(&first);
    env.ledger().with_mut(|l| l.sequence_number += 1);
    let second = round(2, 101_000_000, env.ledger().sequence());
    c.set_round_data(&second);

    // RoundData equality covers all five fields, so this compares the whole
    // record rather than selected fields.
    assert_eq!(c.get_round_data(&1), first);
    assert_eq!(c.get_round_data(&2), second);
    assert_eq!(c.latest_round_data(&0), second);
}

#[test]
fn unknown_round_returns_typed_no_data() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    assert_eq!(c.try_get_round_data(&42), Err(Ok(Error::NoData)));
}

#[test]
fn latest_round_data_on_an_empty_feed_fails_closed() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    assert_eq!(c.try_latest_round_data(&0), Err(Ok(Error::NoData)));
    assert_eq!(c.try_latest_round_data(&3_600), Err(Ok(Error::NoData)));
}

#[test]
fn get_admin_returns_the_address_supplied_at_construction() {
    let (env, id, admin) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    assert_eq!(c.get_admin(), Some(admin));
}

#[test]
fn round_answered_before_it_started_is_rejected() {
    let (env, id, _) = setup();
    let c = ChainlinkConsumerClient::new(&env, &id);
    env.ledger().with_mut(|l| l.sequence_number = 600);

    // Started at ledger 500, answered at ledger 400.
    let backwards = RoundData {
        started_at: 500,
        ..round(1, 100, 400)
    };
    assert_eq!(
        c.try_set_round_data(&backwards),
        Err(Ok(Error::IncompleteRound))
    );
    assert_eq!(
        crate::chainlink::validate_round(&backwards, 600, 0),
        Err(Error::IncompleteRound)
    );

    // The same two ledgers in the right order are accepted.
    let forwards = RoundData {
        started_at: 400,
        ..round(1, 100, 500)
    };
    c.set_round_data(&forwards);
    assert_eq!(c.latest_answer(&0), 100);
}
