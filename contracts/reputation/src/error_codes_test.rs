//! Error-code table tests (issue #1145).
//!
//! `badges::Error`, [`SbtError`] and [`CreditError`] share one `u32` space.
//! These tests keep it collision-free and pin the codes a client sees.

extern crate std;

use super::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use std::{collections::BTreeMap, format, string::String, vec::Vec};

/// Every `(code, variant name)` an enum can produce, found by decoding each
/// possible raw code, so a variant added later is picked up automatically.
fn variants<E>() -> Vec<(u32, String)>
where
    E: TryFrom<soroban_sdk::Error> + core::fmt::Debug,
{
    (0u32..=255)
        .filter_map(|code| {
            E::try_from(soroban_sdk::Error::from_contract_error(code))
                .ok()
                .map(|e| (code, format!("{e:?}")))
        })
        .collect()
}

#[test]
fn each_code_has_exactly_one_meaning_across_the_three_enums() {
    let mut seen: BTreeMap<u32, String> = BTreeMap::new();
    for (code, name) in variants::<Error>()
        .into_iter()
        .chain(variants::<SbtError>())
        .chain(variants::<CreditError>())
    {
        if let Some(prev) = seen.insert(code, name.clone()) {
            assert_eq!(prev, name, "code {code} means both {prev} and {name}");
        }
    }
}

#[test]
fn no_enum_repeats_a_name_under_two_codes() {
    for list in [
        variants::<Error>(),
        variants::<SbtError>(),
        variants::<CreditError>(),
    ] {
        let names: std::collections::BTreeSet<_> = list.iter().map(|(_, n)| n).collect();
        assert_eq!(names.len(), list.len());
    }
}

#[test]
fn documented_table_is_exactly_the_union_of_the_enums() {
    let mut all: BTreeMap<u32, String> = BTreeMap::new();
    for (c, n) in variants::<Error>()
        .into_iter()
        .chain(variants::<SbtError>())
        .chain(variants::<CreditError>())
    {
        all.insert(c, n);
    }
    let expected: [(u32, &str); 15] = [
        (1, "AlreadyInitialized"),
        (2, "NotInitialized"),
        (3, "Unauthorized"),
        (4, "DisputeAlreadyRecorded"),
        (5, "InaccurateOutcome"),
        (6, "BadgeNotFound"),
        (7, "AlreadyIssued"),
        (8, "SbtNotFound"),
        (9, "InvalidClass"),
        (10, "AlreadySlashed"),
        (11, "Revoked"),
        (12, "SbtNonTransferable"),
        (13, "SbtApprovalDisabled"),
        (14, "InvalidConfig"),
        (15, "EscrowAlreadyRecorded"),
    ];
    assert_eq!(all.len(), expected.len());
    for (code, name) in expected {
        assert_eq!(
            all.get(&code).map(String::as_str),
            Some(name),
            "code {code}"
        );
    }
}

fn setup() -> (Env, ReputationClient<'static>) {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register(Reputation, ());
    let client = ReputationClient::new(&env, &id);
    client.initialize(&admin);
    (env, client)
}

#[test]
fn real_failures_surface_the_documented_raw_codes() {
    let (env, client) = setup();
    let who = Address::generate(&env);

    // Badge space.
    client.record_resolution(&who, &1, &true);
    let e = client
        .try_record_resolution(&who, &1, &true)
        .unwrap_err()
        .unwrap();
    assert_eq!(e as u32, 4);

    // SBT space: revoking a credential nobody holds.
    let e = client.try_revoke(&who).unwrap_err().unwrap();
    assert_eq!(e as u32, 8);

    // Credit space.
    client.record_completion(&who, &7);
    let e = client.try_record_completion(&who, &7).unwrap_err().unwrap();
    assert_eq!(e as u32, 15);
    let e = client
        .try_set_score_config(&900, &800)
        .unwrap_err()
        .unwrap();
    assert_eq!(e as u32, 14);
}
