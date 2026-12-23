//! Always-on schema guard for the canonical receipt events (issue #1128).
//!
//! `docs/EVENTS.md` is the human-readable contract an indexer integrates
//! against; this test is the executable copy of it. It pins the exact on-chain
//! shape of the two receipt-scoped events — topic tuple *and* every data-map
//! field — so a rename or a dropped field is a failing test, not a silent
//! break for every downstream reader.
//!
//! `events::publish` is the only writer of receipt events (see `events.rs`), so
//! asserting its output is enough to pin the schema for the whole crate. The
//! equivalent checks in `budget_test.rs` only compile under the `budget-assert`
//! feature; these run on every ordinary `cargo test`.

#[cfg(test)]
mod test {
    use crate::events::{self, AnchorPayload, PrunePayload, ReceiptAction, SCHEMA_VERSION};
    use crate::ReceiptAnchor;
    use soroban_sdk::{testutils::Events as _, vec, BytesN, Env, IntoVal, Symbol};

    /// Every receipt event is published under `(receipt, action, anchor_id)`,
    /// with the typed payload as the data map. `shard_id` lives in the payload,
    /// never in the topics — this test fails if it migrates back.
    #[test]
    fn test_event_shapes_match_docs() {
        let env = Env::default();
        let cid = env.register(ReceiptAnchor, ());

        // receipt/anchor: full AnchorPayload data map.
        let anchor = AnchorPayload {
            schema_version: SCHEMA_VERSION,
            timestamp: 1_700_000_000,
            root: BytesN::from_array(&env, &[7u8; 32]),
            shard_id: 2,
            count: 5,
            period_start: 10,
            period_end: 20,
            anchored_ledger: 42,
        };
        // receipt/prune: full PrunePayload data map (no `root`).
        let prune = PrunePayload {
            schema_version: SCHEMA_VERSION,
            timestamp: 1_700_000_500,
            shard_id: 2,
            start_batch_id: 100,
            end_batch_id: 109,
        };

        env.as_contract(&cid, || {
            events::publish(&env, ReceiptAction::Anchor, 7, anchor.clone());
            events::publish(&env, ReceiptAction::Prune, 100, prune.clone());
        });

        assert_eq!(
            env.events().all().filter_by_contract(&cid),
            vec![
                &env,
                (
                    cid.clone(),
                    (
                        Symbol::new(&env, "receipt"),
                        Symbol::new(&env, "anchor"),
                        7u64,
                    )
                        .into_val(&env),
                    anchor.into_val(&env),
                ),
                (
                    cid.clone(),
                    (
                        Symbol::new(&env, "receipt"),
                        Symbol::new(&env, "prune"),
                        100u64,
                    )
                        .into_val(&env),
                    prune.into_val(&env),
                ),
            ]
        );
    }
}
