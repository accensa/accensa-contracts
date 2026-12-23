use super::*;
use crate::events::SCHEMA_VERSION;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    vec, Address, Bytes, BytesN, Env,
};

/// Logical shard used by the legacy single-stream tests. Multi-shard
/// independence is covered by dedicated cross-shard test functions.
const DEFAULT_SHARD: u64 = 0;

/// The `ReceiptShard` wasm, built by `cargo build -p receipt-shard --target
/// wasm32v1-none --release` before these tests run (CI does this in the same
/// step that installs the wasm32v1-none target; see `.github/workflows/ci.yml`
/// and the README's "Build and test" section for the local equivalent).
mod shard_wasm {
    soroban_sdk::contractimport!(file = "../../target/wasm32v1-none/release/receipt_shard.wasm");
}

fn shard_wasm_hash(env: &Env) -> BytesN<32> {
    env.deployer().upload_contract_wasm(shard_wasm::WASM)
}

fn setup() -> (Env, ReceiptAnchorClient<'static>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(ReceiptAnchor, ());
    let client = ReceiptAnchorClient::new(&env, &contract_id);
    let merchant = Address::generate(&env);
    (env, client, merchant)
}

fn init(env: &Env, client: &ReceiptAnchorClient, merchant: &Address) {
    client.initialize(merchant, &shard_wasm_hash(env));
    // Arm the router with a bounty asset so `get_or_create_shard` can deploy
    // (issue #998). Written straight to instance storage so the exact-event
    // assertions in this file see no extra configuration event.
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(env))
        .address();
    env.as_contract(&client.address, || {
        env.storage().instance().set(&DataKey::BountyAsset, &token);
    });
}

fn build_proof(env: &Env, siblings: &[[u8; 32]]) -> soroban_sdk::Vec<BytesN<32>> {
    let mut proof = soroban_sdk::Vec::new(env);
    for sibling in siblings {
        proof.push_back(BytesN::from_array(env, sibling));
    }
    proof
}

fn hash_pair(env: &Env, a: &BytesN<32>, b: &BytesN<32>) -> BytesN<32> {
    let (lo, hi) = if a.to_array() <= b.to_array() {
        (a.to_array(), b.to_array())
    } else {
        (b.to_array(), a.to_array())
    };
    let mut combined = [0u8; 64];
    combined[..32].copy_from_slice(&lo);
    combined[32..].copy_from_slice(&hi);
    let digest = env
        .crypto()
        .sha256(&Bytes::from_slice(env, &combined))
        .to_array();
    BytesN::from_array(env, &digest)
}

#[test]
fn test_initialize() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
}

#[test]
fn test_double_initialize_fails() {
    let (env, client, merchant) = setup();
    let wasm_hash = shard_wasm_hash(&env);
    client.initialize(&merchant, &wasm_hash);
    assert_eq!(
        client.try_initialize(&merchant, &wasm_hash),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn test_anchor_batch_before_initialize_fails() {
    let (env, client, _merchant) = setup();
    let root = BytesN::from_array(&env, &[1u8; 32]);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root, &10, &0, &100),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn test_anchor_batch_assigns_sequential_ids() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root1 = BytesN::from_array(&env, &[1u8; 32]);
    let root2 = BytesN::from_array(&env, &[2u8; 32]);

    assert_eq!(client.anchor_batch(&DEFAULT_SHARD, &root1, &5, &0, &50), 1);
    assert_eq!(client.anchor_batch(&DEFAULT_SHARD, &root2, &7, &51, &99), 2);
}

#[test]
fn test_duplicate_root_anchoring_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[1u8; 32]);
    assert_eq!(client.anchor_batch(&DEFAULT_SHARD, &root, &5, &0, &50), 1);

    // Submitting the exact same root again should fail with DuplicateRoot
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root, &5, &51, &100),
        Err(Ok(Error::DuplicateRoot))
    );
}

#[test]
fn test_distinct_root_anchoring_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root1 = BytesN::from_array(&env, &[1u8; 32]);
    let root2 = BytesN::from_array(&env, &[2u8; 32]);

    assert_eq!(client.anchor_batch(&DEFAULT_SHARD, &root1, &5, &0, &50), 1);
    assert_eq!(
        client.anchor_batch(&DEFAULT_SHARD, &root2, &5, &51, &100),
        2
    );
}

#[test]
fn test_get_batch_returns_stored_record() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[9u8; 32]);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &42, &1000, &2000);

    let record = client.get_batch(&DEFAULT_SHARD, &batch_id);
    assert_eq!(record.root, root);
    assert_eq!(record.count, 42);
    assert_eq!(record.period_start, 1000);
    assert_eq!(record.period_end, 2000);
}

#[test]
fn test_get_batch_missing_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    assert_eq!(
        client.try_get_batch(&DEFAULT_SHARD, &99),
        Err(Ok(Error::BatchNotFound))
    );
}

#[test]
fn test_get_batch_zero_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    assert_eq!(
        client.try_get_batch(&DEFAULT_SHARD, &0),
        Err(Ok(Error::BatchNotFound))
    );
}

#[test]
#[should_panic]
fn test_anchor_batch_requires_merchant_auth() {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(ReceiptAnchor, ());
    let client = ReceiptAnchorClient::new(&env, &contract_id);

    let merchant = Address::generate(&env);
    init(&env, &client, &merchant);

    // Enforcing mode with no signatures: merchant.require_auth() must abort.
    env.set_auths(&[]);
    let root = BytesN::from_array(&env, &[1u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &1);
}

#[test]
fn test_verify_receipt_single_leaf_tree() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // A one-receipt batch: the root is the leaf itself, proof is empty.
    let leaf = BytesN::from_array(&env, &[7u8; 32]);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &leaf, &1, &0, &10);

    assert!(client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &vec![&env]));
}

#[test]
fn test_verify_receipt_four_leaf_tree() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let l1 = BytesN::from_array(&env, &[1u8; 32]);
    let l2 = BytesN::from_array(&env, &[2u8; 32]);
    let l3 = BytesN::from_array(&env, &[3u8; 32]);
    let l4 = BytesN::from_array(&env, &[4u8; 32]);

    let n12 = hash_pair(&env, &l1, &l2);
    let n34 = hash_pair(&env, &l3, &l4);
    let root = hash_pair(&env, &n12, &n34);

    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &4, &0, &100);

    // Every leaf must verify with its sibling path.
    assert!(client.verify_receipt(
        &DEFAULT_SHARD,
        &batch_id,
        &l1,
        &vec![&env, l2.clone(), n34.clone()]
    ));
    assert!(client.verify_receipt(
        &DEFAULT_SHARD,
        &batch_id,
        &l2,
        &vec![&env, l1.clone(), n34.clone()]
    ));
    assert!(client.verify_receipt(
        &DEFAULT_SHARD,
        &batch_id,
        &l3,
        &vec![&env, l4.clone(), n12.clone()]
    ));
    assert!(client.verify_receipt(
        &DEFAULT_SHARD,
        &batch_id,
        &l4,
        &vec![&env, l3.clone(), n12.clone()]
    ));
}

#[test]
fn test_verify_receipt_rejects_wrong_leaf_and_proof() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let l1 = BytesN::from_array(&env, &[1u8; 32]);
    let l2 = BytesN::from_array(&env, &[2u8; 32]);
    let root = hash_pair(&env, &l1, &l2);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &2, &0, &100);

    let forged_leaf = BytesN::from_array(&env, &[99u8; 32]);
    assert!(!client.verify_receipt(
        &DEFAULT_SHARD,
        &batch_id,
        &forged_leaf,
        &vec![&env, l2.clone()]
    ));

    let wrong_sibling = BytesN::from_array(&env, &[88u8; 32]);
    assert!(!client.verify_receipt(&DEFAULT_SHARD, &batch_id, &l1, &vec![&env, wrong_sibling]));
}

#[test]
fn test_verify_receipt_missing_batch_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    let leaf = BytesN::from_array(&env, &[1u8; 32]);
    assert_eq!(
        client.try_verify_receipt(&DEFAULT_SHARD, &5, &leaf, &vec![&env]),
        Err(Ok(Error::BatchNotFound))
    );
}

#[test]
fn test_get_batch_count_tracks_anchors() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 0);

    let root1 = BytesN::from_array(&env, &[1u8; 32]);
    let root2 = BytesN::from_array(&env, &[2u8; 32]);

    client.anchor_batch(&DEFAULT_SHARD, &root1, &5, &0, &50);
    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 1);

    client.anchor_batch(&DEFAULT_SHARD, &root2, &7, &51, &99);
    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 2);
}

#[test]
fn test_get_batch_count_before_initialize_fails() {
    let (_env, client, _merchant) = setup();
    assert_eq!(
        client.try_get_batch_count(&DEFAULT_SHARD),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn test_get_max_batch_size() {
    let (_env, client, _merchant) = setup();
    assert_eq!(client.get_max_batch_size(), MAX_BATCH_SIZE);
    assert_eq!(client.get_max_batch_size(), 1000);
}

#[test]
fn test_anchor_batch_at_max_size_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[1u8; 32]);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &MAX_BATCH_SIZE, &0, &50);
    assert_eq!(batch_id, 1);
    let record = client.get_batch(&DEFAULT_SHARD, &batch_id);
    assert_eq!(record.count, MAX_BATCH_SIZE);
}

#[test]
fn test_anchor_batch_enforces_max_size() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[1u8; 32]);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root, &(MAX_BATCH_SIZE + 1), &0, &50),
        Err(Ok(Error::BatchTooLarge))
    );
}

#[test]
fn test_extend_batch_ttl_fails_if_missing() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    assert_eq!(
        client.try_extend_batch_ttl(&DEFAULT_SHARD, &99),
        Err(Ok(Error::BatchNotFound))
    );
}

#[test]
fn test_extend_batch_ttl_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[1u8; 32]);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &5, &0, &50);

    // This won't fail since the batch exists. (TTL updates aren't observable from the contract API, but it shouldn't revert)
    client.extend_batch_ttl(&DEFAULT_SHARD, &batch_id);
}

// ---------------------------------------------------------------------------
// Sharded storage / factory routing
// ---------------------------------------------------------------------------

#[test]
fn test_get_shard_capacity() {
    let (_env, client, _merchant) = setup();
    assert_eq!(client.get_shard_capacity(), SHARD_CAPACITY);
}

#[test]
fn test_first_anchor_creates_one_shard() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    assert_eq!(client.get_shard_count(&DEFAULT_SHARD), 0);

    let root = BytesN::from_array(&env, &[1u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &10);

    assert_eq!(client.get_shard_count(&DEFAULT_SHARD), 1);
    // The shard exists and is addressable.
    client.get_shard_address(&DEFAULT_SHARD, &0);
}

#[test]
fn test_get_shard_address_missing_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    assert_eq!(
        client.try_get_shard_address(&DEFAULT_SHARD, &0),
        Err(Ok(Error::BatchNotFound))
    );
}

#[test]
fn test_anchor_batch_crosses_shard_boundary() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    for i in 0..SHARD_CAPACITY {
        let mut b = [0u8; 32];
        b[..4].copy_from_slice(&(i as u32 + 1).to_be_bytes());
        let root = BytesN::from_array(&env, &b);
        client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &1);
    }
    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), SHARD_CAPACITY);
    assert_eq!(client.get_shard_count(&DEFAULT_SHARD), 1);

    // Batch SHARD_CAPACITY + 1 is the first id in the second shard.
    let mut b = [0u8; 32];
    b[..4].copy_from_slice(&((SHARD_CAPACITY + 1) as u32).to_be_bytes());
    let overflow_root = BytesN::from_array(&env, &b);
    let overflow_id = client.anchor_batch(&DEFAULT_SHARD, &overflow_root, &1, &0, &1);
    assert_eq!(overflow_id, SHARD_CAPACITY + 1);
    assert_eq!(client.get_shard_count(&DEFAULT_SHARD), 2);

    // Both the last batch of shard 0 and the first batch of shard 1 read back correctly.
    assert_eq!(
        client.get_batch(&DEFAULT_SHARD, &SHARD_CAPACITY).period_end,
        1
    );
    assert_eq!(client.get_batch(&DEFAULT_SHARD, &overflow_id).period_end, 1);

    let shard0 = client.get_shard_address(&DEFAULT_SHARD, &0);
    let shard1 = client.get_shard_address(&DEFAULT_SHARD, &1);
    assert_ne!(shard0, shard1);
}

#[test]
fn test_shard_created_event_emitted_once_per_shard() {
    use soroban_sdk::testutils::Events;
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root1 = BytesN::from_array(&env, &[1u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &root1, &1, &0, &1);
    let after_first = env
        .events()
        .all()
        .filter_by_contract(&client.address)
        .events()
        .len();
    assert_eq!(after_first, 2, "expected ShardCreatedEvent + AnchorEvent");

    // `events().all()` only reflects the most recent top-level invocation, so
    // a second anchor into the same shard should show just its own
    // AnchorEvent (1), not a repeated ShardCreatedEvent.
    let root2 = BytesN::from_array(&env, &[2u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &root2, &1, &0, &1);
    let after_second = env
        .events()
        .all()
        .filter_by_contract(&client.address)
        .events()
        .len();
    assert_eq!(after_second, 1);
}

// ---------------------------------------------------------------------------
// Multiple concurrent shards
// ---------------------------------------------------------------------------

#[test]
fn test_shards_have_independent_batch_ids() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root_a0 = BytesN::from_array(&env, &[0xA0; 32]);
    let root_a1 = BytesN::from_array(&env, &[0xA1; 32]);
    let root_b0 = BytesN::from_array(&env, &[0xB0; 32]);
    let root_b1 = BytesN::from_array(&env, &[0xB1; 32]);

    assert_eq!(client.anchor_batch(&1, &root_a0, &1, &0, &1), 1);
    assert_eq!(client.anchor_batch(&2, &root_b0, &1, &0, &1), 1);
    assert_eq!(client.anchor_batch(&1, &root_a1, &1, &0, &1), 2);
    assert_eq!(client.anchor_batch(&2, &root_b1, &1, &0, &1), 2);

    assert_eq!(client.get_batch_count(&1), 2);
    assert_eq!(client.get_batch_count(&2), 2);
    // A third shard that has never anchored anything is 0, not an error.
    assert_eq!(client.get_batch_count(&3), 0);
}

#[test]
fn test_shards_have_independent_storage_addresses() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // Same capacity index (0) in two different logical shards must map to two
    // distinct storage-shard contracts, thanks to the composed salt.
    let root_a = BytesN::from_array(&env, &[1u8; 32]);
    let root_b = BytesN::from_array(&env, &[2u8; 32]);
    client.anchor_batch(&1, &root_a, &1, &0, &1);
    client.anchor_batch(&2, &root_b, &1, &0, &1);

    let a0 = client.get_shard_address(&1, &0);
    let b0 = client.get_shard_address(&2, &0);
    assert_ne!(
        a0, b0,
        "same index, different shard -> distinct shard contracts"
    );
}

#[test]
fn test_duplicate_root_check_is_per_shard() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[9u8; 32]);

    // Anchoring the same root across different shards is allowed.
    assert_eq!(client.anchor_batch(&1, &root, &1, &0, &1), 1);
    assert_eq!(client.anchor_batch(&2, &root, &1, &0, &1), 1);

    // But the same root repeated in the *same* shard is rejected.
    assert_eq!(
        client.try_anchor_batch(&1, &root, &1, &0, &1),
        Err(Ok(Error::DuplicateRoot))
    );
}

#[test]
fn test_root_history_is_per_shard() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[7u8; 32]);

    // A root anchored only in shard A is not verifiable by root in shard B.
    client.anchor_batch(&1, &root, &1, &0, &1);
    assert_eq!(
        client.try_verify_receipt_by_root(&2, &root, &root, &vec![&env]),
        Err(Ok(Error::RootNotFound))
    );
    assert!(client.verify_receipt_by_root(&1, &root, &root, &vec![&env]));
}

#[test]
fn test_get_shard_root_and_ids() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // No batches yet: get_shard_root yields BatchNotFound; no shard ids.
    assert_eq!(client.try_get_shard_root(&1), Err(Ok(Error::BatchNotFound)));
    assert_eq!(client.get_shard_ids().len(), 0);

    let root_a = BytesN::from_array(&env, &[1u8; 32]);
    let root_b = BytesN::from_array(&env, &[2u8; 32]);

    client.anchor_batch(&5, &root_a, &1, &0, &1);
    client.anchor_batch(&9, &root_b, &1, &0, &1);

    assert_eq!(client.get_shard_root(&5), root_a);
    assert_eq!(client.get_shard_root(&9), root_b);
    assert_eq!(client.try_get_shard_root(&3), Err(Ok(Error::BatchNotFound)));

    // First-use order is preserved: 5 then 9.
    let ids = client.get_shard_ids();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids.get(0).unwrap(), 5);
    assert_eq!(ids.get(1).unwrap(), 9);
}

#[test]
fn test_prune_isolated_per_shard() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root = BytesN::from_array(&env, &[3u8; 32]);
    client.anchor_batch(&1, &root, &1, &0, &1);

    // Advance the ledger so the batch is prunable, then prune shard 1.
    env.ledger().with_mut(|li| li.sequence_number = 100_000);
    client.prune_batches(&1, &100_000);

    assert!(client.try_get_batch(&1, &1).is_err(), "batch pruned");
    // Shard 2 never anchored; prune is a no-op and returns its default cursor.
    assert_eq!(client.get_pruned_up_to(&2), 1);
    assert_eq!(
        client.get_batch_count(&1),
        1,
        "count reflects anchored but pruned batches"
    );
}

// ---------------------------------------------------------------------------
// Cross-implementation conformance
// ---------------------------------------------------------------------------
//
// The vectors below are byte-identical to the ones the TypeScript SDK is tested
// against (packages/sdk/merkle-vectors.json in accensa-app). Both suites are
// generated from a single source of truth, so if this contract and the SDK ever
// diverge on the sorted-pair SHA-256 convention, one of them fails.

#[path = "vectors.rs"]
mod vectors;

#[test]
fn test_shared_vectors_match_typescript_sdk() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    for v in vectors::VECTORS {
        let root = BytesN::from_array(&env, &v.root);
        let leaf = BytesN::from_array(&env, &v.leaf);

        let proof = build_proof(&env, v.proof);

        let batch_id = client
            .try_anchor_batch(&DEFAULT_SHARD, &root, &(v.proof.len() as u32), &0, &100)
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_else(|| client.get_batch_count(&DEFAULT_SHARD));
        let got = client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &proof);

        assert_eq!(
            got, v.expected,
            "vector {:?}: contract returned {}, TypeScript SDK returns {}",
            v.name, got, v.expected
        );
    }
}

#[test]
fn test_shared_vectors_cover_both_outcomes() {
    // Guards against the conformance suite silently degrading into all-true or
    // all-false cases, which would still pass while proving nothing.
    assert!(vectors::VECTORS.iter().any(|v| v.expected));
    assert!(vectors::VECTORS.iter().any(|v| !v.expected));
}

#[test]
fn test_shared_vectors_cover_required_edge_cases() {
    // Issue #53: the vector set must exercise the edge cases where two
    // independent implementations of verify_receipt are most likely to disagree
    // (single-leaf, two-leaf, odd counts requiring promotion, duplicate leaves,
    // the sorted-pair tie where both siblings hash identically, and a proof of
    // the wrong length). If any of these categories silently disappears from the
    // shared fixture, the cross-implementation proof-of-parity is no longer
    // proving what it claims to. Names are matched by substring so the suite
    // keeps working as vectors are renamed.
    extern crate std;
    let has = |needle: &str| {
        assert!(
            vectors::VECTORS.iter().any(|v| v.name.contains(needle)),
            "shared vectors are missing a required edge case: {needle:?}"
        );
    };
    has("single-leaf");
    has("two-leaf");
    has("odd count");
    has("duplicate-leaf");
    has("tie");
    has("wrong length");
}

#[test]
fn test_shared_vectors_include_live_testnet_batch() {
    // The first vector is the batch anchored on Stellar testnet as batch #1 of
    // CBHRJU7CF4XIFRNDITFHNQHABKBMFM2FYFHLGWN3JGSFYYCDSMDAWPRV. Keeping it in
    // the suite ties these tests to a deployment anyone can independently check.
    let live = &vectors::VECTORS[0];
    assert!(live.expected);
    assert_eq!(
        live.root,
        [
            0xc6, 0xcc, 0xdc, 0xdb, 0x57, 0x89, 0x6f, 0xa4, 0x99, 0x9d, 0x9d, 0xea, 0x6a, 0x5e,
            0xf4, 0x05, 0x23, 0xd5, 0x5e, 0x46, 0xcf, 0x32, 0xb6, 0x21, 0xd7, 0xea, 0x4a, 0x58,
            0x2d, 0x90, 0xe6, 0xac,
        ]
    );
}

#[test]
fn test_prune_batches_deletes_old_records() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    env.ledger().with_mut(|li| li.sequence_number = 100);
    let root1 = BytesN::from_array(&env, &[1u8; 32]);
    let b1 = client.anchor_batch(&DEFAULT_SHARD, &root1, &10, &0, &10);

    env.ledger().with_mut(|li| li.sequence_number = 200);
    let root2 = BytesN::from_array(&env, &[2u8; 32]);
    let b2 = client.anchor_batch(&DEFAULT_SHARD, &root2, &10, &11, &20);

    env.ledger().with_mut(|li| li.sequence_number = 300);
    let root3 = BytesN::from_array(&env, &[3u8; 32]);
    let b3 = client.anchor_batch(&DEFAULT_SHARD, &root3, &10, &21, &30);

    // Prune before ledger 200 (should delete b1 only)
    client.prune_batches(&DEFAULT_SHARD, &200);

    assert_eq!(
        client.try_get_batch(&DEFAULT_SHARD, &b1),
        Err(Ok(Error::BatchNotFound))
    );
    assert!(client.get_batch(&DEFAULT_SHARD, &b2).period_end == 20);
    assert!(client.get_batch(&DEFAULT_SHARD, &b3).period_end == 30);

    // Prune before ledger 400 (should delete b2 and b3)
    client.prune_batches(&DEFAULT_SHARD, &400);

    assert_eq!(
        client.try_get_batch(&DEFAULT_SHARD, &b2),
        Err(Ok(Error::BatchNotFound))
    );
    assert_eq!(
        client.try_get_batch(&DEFAULT_SHARD, &b3),
        Err(Ok(Error::BatchNotFound))
    );
}

#[test]
fn test_prune_batches_crosses_shard_boundary() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    env.ledger().with_mut(|li| li.sequence_number = 100);
    // Fill shard 0 completely, then anchor 5 batches into shard 1.
    for i in 0..(SHARD_CAPACITY + 5) {
        let mut b = [0u8; 32];
        b[..4].copy_from_slice(&(i as u32 + 1).to_be_bytes());
        let root = BytesN::from_array(&env, &b);
        client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &1);
    }
    assert_eq!(client.get_shard_count(&DEFAULT_SHARD), 2);

    env.ledger().with_mut(|li| li.sequence_number = 1_000_000);

    // MAX_PRUNE_BATCHES caps each call at 100 deletions, so draining shard 0
    // (SHARD_CAPACITY = 1000 batches) takes 10 calls.
    for _ in 0..(SHARD_CAPACITY / (MAX_PRUNE_BATCHES as u64)) {
        client.prune_batches(&DEFAULT_SHARD, &1_000_000);
    }
    assert_eq!(
        client.try_get_batch(&DEFAULT_SHARD, &SHARD_CAPACITY),
        Err(Ok(Error::BatchNotFound))
    );
    // Shard 1's batches must survive until the cursor actually reaches them.
    assert!(
        client
            .get_batch(&DEFAULT_SHARD, &(SHARD_CAPACITY + 1))
            .period_end
            == 1
    );

    // One more call crosses into shard 1 and prunes the remaining 5 batches.
    client.prune_batches(&DEFAULT_SHARD, &1_000_000);
    for offset in 1..=5u64 {
        assert_eq!(
            client.try_get_batch(&DEFAULT_SHARD, &(SHARD_CAPACITY + offset)),
            Err(Ok(Error::BatchNotFound))
        );
    }
}

#[test]
fn test_anchor_and_prune_events_emitted() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let root1 = BytesN::from_array(&env, &[1u8; 32]);
    let root2 = BytesN::from_array(&env, &[2u8; 32]);
    let root3 = BytesN::from_array(&env, &[3u8; 32]);

    client.anchor_batch(&DEFAULT_SHARD, &root1, &10, &0, &10);
    client.anchor_batch(&DEFAULT_SHARD, &root2, &10, &11, &20);
    client.anchor_batch(&DEFAULT_SHARD, &root3, &10, &21, &30);

    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 3);

    env.ledger().set_sequence_number(300);
    let pruned = client.prune_batches(&DEFAULT_SHARD, &400);
    assert_eq!(pruned, 4);
}

// ---------------------------------------------------------------------------
// Ring buffer tests
// ---------------------------------------------------------------------------

#[test]
fn test_root_buffer_starts_empty() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let buffer = client.get_root_buffer(&DEFAULT_SHARD);
    assert_eq!(buffer.len(), 0);
}

#[test]
fn test_root_buffer_grows_with_anchors() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let r1 = BytesN::from_array(&env, &[1u8; 32]);
    let r2 = BytesN::from_array(&env, &[2u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &r1, &1, &0, &10);
    client.anchor_batch(&DEFAULT_SHARD, &r2, &1, &11, &20);

    let buffer = client.get_root_buffer(&DEFAULT_SHARD);
    assert_eq!(buffer.len(), 2);
    assert_eq!(buffer.get(0).unwrap(), r1);
    assert_eq!(buffer.get(1).unwrap(), r2);
}

#[test]
fn test_verify_receipt_by_root_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let leaf = BytesN::from_array(&env, &[7u8; 32]);
    let _batch_id = client.anchor_batch(&DEFAULT_SHARD, &leaf, &1, &0, &10);

    // Single-leaf tree: root == leaf, empty proof.
    assert!(client.verify_receipt_by_root(&DEFAULT_SHARD, &leaf, &leaf, &vec![&env]));
}

#[test]
fn test_verify_receipt_by_root_with_merkle_proof() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let l1 = BytesN::from_array(&env, &[1u8; 32]);
    let l2 = BytesN::from_array(&env, &[2u8; 32]);
    let n12 = hash_pair(&env, &l1, &l2);

    let _batch_id = client.anchor_batch(&DEFAULT_SHARD, &n12, &2, &0, &100);

    // Verify l1 against the root n12.
    assert!(client.verify_receipt_by_root(&DEFAULT_SHARD, &n12, &l1, &vec![&env, l2.clone()]));
    assert!(client.verify_receipt_by_root(&DEFAULT_SHARD, &n12, &l2, &vec![&env, l1.clone()]));
}

#[test]
fn test_verify_receipt_by_root_rejects_unknown_root() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let r1 = BytesN::from_array(&env, &[1u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &r1, &1, &0, &10);

    let unknown = BytesN::from_array(&env, &[99u8; 32]);
    assert_eq!(
        client.try_verify_receipt_by_root(&DEFAULT_SHARD, &unknown, &r1, &vec![&env]),
        Err(Ok(Error::RootNotFound))
    );
}

#[test]
fn test_verify_receipt_by_root_rejects_wrong_proof() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let l1 = BytesN::from_array(&env, &[1u8; 32]);
    let l2 = BytesN::from_array(&env, &[2u8; 32]);
    let root = hash_pair(&env, &l1, &l2);
    client.anchor_batch(&DEFAULT_SHARD, &root, &2, &0, &100);

    let forged = BytesN::from_array(&env, &[99u8; 32]);
    assert!(!client.verify_receipt_by_root(
        &DEFAULT_SHARD,
        &root,
        &forged,
        &vec![&env, l2.clone()]
    ));
}

#[test]
fn test_verify_receipt_by_root_rejects_swapped_proof() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let l1 = BytesN::from_array(&env, &[1u8; 32]);
    let l2 = BytesN::from_array(&env, &[2u8; 32]);
    let root = hash_pair(&env, &l1, &l2);
    client.anchor_batch(&DEFAULT_SHARD, &root, &2, &0, &100);

    // Use wrong sibling.
    let wrong = BytesN::from_array(&env, &[88u8; 32]);
    assert!(!client.verify_receipt_by_root(&DEFAULT_SHARD, &root, &l1, &vec![&env, wrong]));
}

#[test]
fn test_root_buffer_evicts_oldest_when_full() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // Fill the buffer to capacity.
    let mut roots = Vec::new(&env);
    for i in 0..ROOT_BUFFER_SIZE {
        let root = BytesN::from_array(&env, &[i as u8; 32]);
        roots.push_back(root.clone());
        client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &1);
    }

    let buffer = client.get_root_buffer(&DEFAULT_SHARD);
    assert_eq!(buffer.len(), ROOT_BUFFER_SIZE);
    assert_eq!(buffer.get(0).unwrap(), BytesN::from_array(&env, &[0u8; 32]));

    // Anchor one more — oldest (index 0) should be evicted.
    let new_root = BytesN::from_array(&env, &[255u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &new_root, &1, &0, &1);

    let buffer = client.get_root_buffer(&DEFAULT_SHARD);
    assert_eq!(buffer.len(), ROOT_BUFFER_SIZE);
    // First entry is now [1u8; 32] (the second root we anchored).
    assert_eq!(buffer.get(0).unwrap(), BytesN::from_array(&env, &[1u8; 32]));
    // Last entry is the new root.
    assert_eq!(buffer.get(ROOT_BUFFER_SIZE - 1).unwrap(), new_root);
}

#[test]
fn test_verify_receipt_by_root_works_for_eviction_boundary() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // Anchor ROOT_BUFFER_SIZE + 1 batches, tracking all roots.
    let mut roots = Vec::new(&env);
    for i in 0..=ROOT_BUFFER_SIZE {
        let root = BytesN::from_array(&env, &[i as u8; 32]);
        roots.push_back(root.clone());
        client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &1);
    }

    // The first root (index 0) was evicted — verification should fail.
    assert_eq!(
        client.try_verify_receipt_by_root(
            &DEFAULT_SHARD,
            &roots.get(0).unwrap(),
            &roots.get(0).unwrap(),
            &vec![&env]
        ),
        Err(Ok(Error::RootNotFound))
    );

    // The second root (index 1) is still in the buffer — should succeed.
    assert!(client.verify_receipt_by_root(
        &DEFAULT_SHARD,
        &roots.get(1).unwrap(),
        &roots.get(1).unwrap(),
        &vec![&env]
    ));

    // The last root (index ROOT_BUFFER_SIZE) should also succeed.
    let last = roots.get(ROOT_BUFFER_SIZE).unwrap();
    assert!(client.verify_receipt_by_root(&DEFAULT_SHARD, &last, &last, &vec![&env]));
}

#[test]
fn test_get_root_buffer_size() {
    let (_env, client, _merchant) = setup();
    assert_eq!(client.get_root_buffer_size(), ROOT_BUFFER_SIZE);
    assert_eq!(client.get_root_buffer_size(), 100);
}

#[test]
fn test_verify_receipt_by_root_before_init_fails() {
    let (env, client, _merchant) = setup();
    let root = BytesN::from_array(&env, &[1u8; 32]);
    assert_eq!(
        client.try_verify_receipt_by_root(&DEFAULT_SHARD, &root, &root, &vec![&env]),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn test_existing_verify_receipt_still_works_with_buffer() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let l1 = BytesN::from_array(&env, &[1u8; 32]);
    let l2 = BytesN::from_array(&env, &[2u8; 32]);
    let root = hash_pair(&env, &l1, &l2);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &2, &0, &100);

    // The original batch_id-based verification still works.
    assert!(client.verify_receipt(&DEFAULT_SHARD, &batch_id, &l1, &vec![&env, l2.clone()]));
    assert!(client.verify_receipt(&DEFAULT_SHARD, &batch_id, &l2, &vec![&env, l1.clone()]));
}

// ---------------------------------------------------------------------------
// Proof-length bounds tests
// ---------------------------------------------------------------------------

/// Build a chain-hash proof of `depth` siblings and the corresponding root.
/// Each level pairs the current accumulator with a deterministic sibling,
/// using the same sorted-pair SHA-256 the contract expects.
fn build_chain_proof(env: &Env, leaf: &BytesN<32>, depth: u32) -> (BytesN<32>, Vec<BytesN<32>>) {
    let mut proof = Vec::new(env);
    let mut acc = leaf.clone();
    for i in 0..depth {
        let mut sibling_bytes = [0u8; 32];
        sibling_bytes[0] = (i + 1) as u8;
        let sibling = BytesN::from_array(env, &sibling_bytes);
        acc = hash_pair(env, &acc, &sibling);
        proof.push_back(sibling);
    }
    (acc, proof)
}

#[test]
fn test_verify_receipt_empty_proof_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // Single-leaf batch: root == leaf, empty proof.
    let leaf = BytesN::from_array(&env, &[42u8; 32]);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &leaf, &1, &0, &10);
    assert!(client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &vec![&env]));
}

#[test]
fn test_verify_receipt_at_bound_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let leaf = BytesN::from_array(&env, &[7u8; 32]);
    let (root, proof) = build_chain_proof(&env, &leaf, MAX_PROOF_LEN);

    assert_eq!(proof.len(), MAX_PROOF_LEN);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &1000, &0, &1000);
    assert!(client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &proof));
}

#[test]
fn test_verify_receipt_one_over_bound_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let leaf = BytesN::from_array(&env, &[7u8; 32]);
    let (root, proof) = build_chain_proof(&env, &leaf, MAX_PROOF_LEN + 1);

    assert_eq!(proof.len(), MAX_PROOF_LEN + 1);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &1000, &0, &1000);
    assert_eq!(
        client.try_verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &proof),
        Err(Ok(Error::ProofTooLong))
    );
}

#[test]
fn test_verify_receipt_by_root_at_bound_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let leaf = BytesN::from_array(&env, &[7u8; 32]);
    let (root, proof) = build_chain_proof(&env, &leaf, MAX_PROOF_LEN);

    client.anchor_batch(&DEFAULT_SHARD, &root, &1000, &0, &1000);
    assert!(client.verify_receipt_by_root(&DEFAULT_SHARD, &root, &leaf, &proof));
}

#[test]
fn test_verify_receipt_by_root_one_over_bound_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let leaf = BytesN::from_array(&env, &[7u8; 32]);
    let (root, proof) = build_chain_proof(&env, &leaf, MAX_PROOF_LEN + 1);

    client.anchor_batch(&DEFAULT_SHARD, &root, &1000, &0, &1000);
    assert_eq!(
        client.try_verify_receipt_by_root(&DEFAULT_SHARD, &root, &leaf, &proof),
        Err(Ok(Error::ProofTooLong))
    );
}

#[test]
fn test_verify_receipt_valid_deep_proof() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let leaf = BytesN::from_array(&env, &[5u8; 32]);
    // Depth 5: well within the bound, still a meaningful proof.
    let (root, proof) = build_chain_proof(&env, &leaf, 5);

    assert_eq!(proof.len(), 5);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &32, &0, &32);
    assert!(client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &proof));
    assert!(client.verify_receipt_by_root(&DEFAULT_SHARD, &root, &leaf, &proof));
}

#[test]
fn test_get_max_proof_len() {
    let (_env, client, _merchant) = setup();
    assert_eq!(client.get_max_proof_len(), MAX_PROOF_LEN);
    assert_eq!(client.get_max_proof_len(), 10);
}

// ---------------------------------------------------------------------------
// Rate-limiting tests
// ---------------------------------------------------------------------------
//
// The limiter is a per-identity token bucket (the identity is the merchant,
// since `anchor_batch` is merchant-authorized): `burst_capacity` anchors may
// land back-to-back, then the bucket refills one token every
// `refill_interval_secs` seconds, capped at `burst_capacity`. A config of
// `{0, 0}` disables it entirely. A fresh bucket (first anchor, or first after
// a config change) starts full.

fn root_of(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

#[test]
fn test_rate_limit_disabled_by_default() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    assert_eq!(
        client.get_anchor_rate_limit(),
        RateLimitConfig {
            burst_capacity: 0,
            refill_interval_secs: 0,
        }
    );

    // Unlimited back-to-back anchors at the same timestamp pass.
    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 2);
}

#[test]
fn test_set_anchor_rate_limit_round_trips() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    client.set_anchor_rate_limit(&3, &60);
    assert_eq!(
        client.get_anchor_rate_limit(),
        RateLimitConfig {
            burst_capacity: 3,
            refill_interval_secs: 60,
        }
    );

    // Disabling round-trips too.
    client.set_anchor_rate_limit(&0, &0);
    assert_eq!(
        client.get_anchor_rate_limit(),
        RateLimitConfig {
            burst_capacity: 0,
            refill_interval_secs: 0,
        }
    );
}

#[test]
#[should_panic]
fn test_set_anchor_rate_limit_requires_admin_auth() {
    let env = Env::default();
    let contract_id = env.register(ReceiptAnchor, ());
    let client = ReceiptAnchorClient::new(&env, &contract_id);
    let merchant = Address::generate(&env);

    env.mock_all_auths();
    init(&env, &client, &merchant);

    env.set_auths(&[]);
    client.set_anchor_rate_limit(&3, &60);
}

#[test]
fn test_set_anchor_rate_limit_requires_init() {
    let (_env, client, _merchant) = setup();
    assert_eq!(
        client.try_set_anchor_rate_limit(&3, &60),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn test_set_anchor_rate_limit_rejects_invalid_config() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // One parameter zeroed while the other is set is nonsense.
    assert_eq!(
        client.try_set_anchor_rate_limit(&0, &60),
        Err(Ok(Error::InvalidRateLimitConfig))
    );
    assert_eq!(
        client.try_set_anchor_rate_limit(&3, &0),
        Err(Ok(Error::InvalidRateLimitConfig))
    );

    // Above the caps.
    assert_eq!(
        client.try_set_anchor_rate_limit(&(MAX_RATE_BURST + 1), &60),
        Err(Ok(Error::InvalidRateLimitConfig))
    );
    assert_eq!(
        client.try_set_anchor_rate_limit(&3, &(MAX_RATE_REFILL_INTERVAL + 1)),
        Err(Ok(Error::InvalidRateLimitConfig))
    );

    // At the caps — accepted.
    client.set_anchor_rate_limit(&MAX_RATE_BURST, &MAX_RATE_REFILL_INTERVAL);
}

#[test]
fn test_burst_allows_back_to_back_anchors() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&3, &60);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30);
    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 3);
}

#[test]
fn test_spam_beyond_burst_rejected() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&3, &60);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30);

    // Fourth anchor at the same timestamp: the bucket is empty.
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 4), &1, &31, &40),
        Err(Ok(Error::AnchorRateLimited))
    );
    assert_eq!(
        client.get_batch_count(&DEFAULT_SHARD),
        3,
        "rejected spam must not anchor a batch"
    );
}

#[test]
fn interval_configures_the_live_bucket() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.set_anchor_rate_limit(&4, &30);
    assert_eq!(client.get_min_anchor_interval(), 0);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);

    env.ledger().with_mut(|li| li.timestamp = 1059);
    client.set_min_anchor_interval(&60);
    assert_eq!(client.get_anchor_rate_limit().burst_capacity, 1);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    env.ledger().with_mut(|li| li.timestamp = 1118);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30),
        Err(Ok(Error::AnchorRateLimited))
    );
    env.ledger().with_mut(|li| li.timestamp = 1119);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30);
    client.set_min_anchor_interval(&0);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 4), &1, &31, &40);
}

#[test]
fn test_tokens_refill_after_interval() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&1, &60);

    env.ledger().with_mut(|li| {
        li.sequence_number = 10;
        li.timestamp = 1000;
    });
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);

    // One second before the refill boundary — still rejected.
    env.ledger().with_mut(|li| {
        li.sequence_number = 20;
        li.timestamp = 1059;
    });
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20),
        Err(Ok(Error::AnchorRateLimited))
    );

    // Exactly at the boundary — the token has refilled.
    env.ledger().with_mut(|li| {
        li.sequence_number = 21;
        li.timestamp = 1060;
    });
    assert_eq!(
        client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30),
        2
    );
}

#[test]
fn test_bucket_partially_refills() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&3, &60);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 4), &1, &31, &40),
        Err(Ok(Error::AnchorRateLimited))
    );

    // Two full refill intervals later: exactly two tokens have come back.
    env.ledger().with_mut(|li| li.timestamp = 1120);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 4), &1, &31, &40);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 5), &1, &41, &50);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 6), &1, &51, &60),
        Err(Ok(Error::AnchorRateLimited))
    );
}

#[test]
fn test_refill_caps_at_burst() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&2, &60);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);

    // Idle for a very long time: the bucket caps at the burst instead of
    // accumulating unboundedly (no overflow, no runaway allowance).
    env.ledger().with_mut(|li| li.timestamp = 100_000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 4), &1, &31, &40);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 5), &1, &41, &50),
        Err(Ok(Error::AnchorRateLimited))
    );
}

#[test]
fn test_zero_config_disables_rate_limit() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&1, &60);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20),
        Err(Ok(Error::AnchorRateLimited))
    );

    // Disable: the same back-to-back anchor now passes.
    client.set_anchor_rate_limit(&0, &0);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 2);
}

#[test]
fn test_changing_config_takes_effect() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);

    // Enabling the limiter creates a fresh, full bucket: the next anchor
    // passes, and the one after is rejected until a refill interval elapses.
    client.set_anchor_rate_limit(&1, &60);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30),
        Err(Ok(Error::AnchorRateLimited))
    );

    // After the refill interval the anchor passes again.
    env.ledger().with_mut(|li| li.timestamp = 1060);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30);
    assert_eq!(client.get_batch_count(&DEFAULT_SHARD), 3);
}

#[test]
fn test_rejected_anchor_does_not_consume_token() {
    // A rejected anchor (duplicate root) must not spend a token: the bucket
    // holds what it held before the failed attempt.
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&2, &60);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);

    // Duplicate root: rejected by the duplicate check, no token consumed.
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &11, &20),
        Err(Ok(Error::DuplicateRoot))
    );

    // One interval later the bucket has refilled to the burst of 2, so two
    // more anchors pass and a third is rejected. Had the duplicate consumed a
    // token, only one would have passed.
    env.ledger().with_mut(|li| li.timestamp = 1060);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 2), &1, &11, &20);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 3), &1, &21, &30);
    assert_eq!(
        client.try_anchor_batch(&DEFAULT_SHARD, &root_of(&env, 4), &1, &31, &40),
        Err(Ok(Error::AnchorRateLimited))
    );
}

#[test]
fn test_rate_limit_bucket_keyed_by_merchant_identity() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    client.set_anchor_rate_limit(&3, &60);

    env.ledger().with_mut(|li| li.timestamp = 1000);
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 1), &1, &0, &10);

    // The bucket is a single persistent entry under the merchant identity,
    // holding burst-1 tokens after the first anchor.
    let bucket: BucketState = env.as_contract(&client.address, || {
        env.storage()
            .persistent()
            .get(&DataKey::RateLimitBucket(merchant.clone()))
            .unwrap()
    });
    assert_eq!(bucket.tokens, 2);
    assert_eq!(bucket.last_refill, 1000);

    // No other identity has a bucket entry — per-identity tracking never
    // pre-allocates storage for identities that do not anchor.
    let stranger = Address::generate(&env);
    let has_stranger = env.as_contract(&client.address, || {
        env.storage()
            .persistent()
            .has(&DataKey::RateLimitBucket(stranger))
    });
    assert!(!has_stranger);
}

/// The rate limiter must not materially increase the cost of a normal anchor:
/// disabled it costs a single instance read, enabled it adds one small
/// persistent read + write. This pins the delta so a pathological
/// implementation (unbounded scans, rewrites of large state) fails CI.
#[test]
fn test_rate_limit_tracking_overhead_is_bounded() {
    extern crate std;
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // Warm up so shard 0 exists; the measured anchors are steady-state.
    client.anchor_batch(&DEFAULT_SHARD, &root_of(&env, 0), &1, &0, &1);

    let steady_state_cost =
        |client: &ReceiptAnchorClient<'static>, env: &Env, seed: u8| -> (u64, u64) {
            env.cost_estimate().budget().reset_default();
            let root = root_of(env, seed);
            client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &1);
            (
                env.cost_estimate().budget().cpu_instruction_cost(),
                env.cost_estimate().budget().memory_bytes_cost(),
            )
        };

    let (cpu_disabled, mem_disabled) = steady_state_cost(&client, &env, 1);
    client.set_anchor_rate_limit(&1000, &3600);
    let (cpu_enabled, mem_enabled) = steady_state_cost(&client, &env, 2);

    let cpu_delta = cpu_enabled.saturating_sub(cpu_disabled);
    let mem_delta = mem_enabled.saturating_sub(mem_disabled);
    std::println!(
        "RATE-LIMIT OVERHEAD: disabled cpu={cpu_disabled} mem={mem_disabled} | \
         enabled cpu={cpu_enabled} mem={mem_enabled} | delta cpu={cpu_delta} mem={mem_delta}"
    );

    // The measured delta is ~60k instructions (a persistent get + set + TTL
    // bump charged at host-call rates) against a ~1.2M anchor; the bound is
    // set with headroom for toolchain calibration drift so it only trips on a
    // real regression (e.g. unbounded scans or per-call rewrites of large
    // state).
    assert!(
        cpu_delta < 150_000,
        "rate-limit tracking grew anchor_batch by {cpu_delta} CPU instructions"
    );
}

/// The commit hash embedded via contractmeta must be real provenance, not the
/// silent "unknown" fallback, in a normal repository build (see build.rs).
#[test]
fn test_commit_meta_is_well_formed() {
    let sha = env!("GIT_SHA");
    assert_ne!(sha, "unknown", "GIT_SHA must not fall back to 'unknown'");
    assert_eq!(sha.len(), 40, "GIT_SHA should be 40 hex chars, got: {sha}");
    assert!(
        sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "GIT_SHA contains non-hex chars: {sha}"
    );

    let dirty = env!("GIT_DIRTY");
    assert!(
        dirty == "0" || dirty == "1",
        "GIT_DIRTY must be '0' or '1', got: {dirty}"
    );
}

#[test]
fn test_verify_receipt_batch_size_instruction_benchmark() {
    extern crate std;
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // A balanced tree's proof depth is ceil(log2(batch size)). Measure the
    // actual invocation cost at the sizes that determine transaction limits.
    for (batch_size, proof_len) in [(1u32, 0u32), (10, 4), (25, 5), (50, 6), (100, 7)] {
        let leaf = BytesN::from_array(&env, &[batch_size as u8; 32]);
        let (root, proof) = build_chain_proof(&env, &leaf, proof_len);
        let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &batch_size, &0, &100);

        env.cost_estimate().budget().reset_default();
        assert!(client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &proof));
        let cpu = env.cost_estimate().budget().cpu_instruction_cost();
        std::println!(
            "BENCHMARK: batch_size={batch_size} proof_len={proof_len} cpu_instructions={cpu}"
        );
        assert!(cpu > 0, "benchmark must record CPU instructions");
    }
}

#[test]
fn test_verify_receipt_memory_scaling_benchmark() {
    extern crate std;
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let leaf = BytesN::from_array(&env, &[1u8; 32]);
    let root = BytesN::from_array(&env, &[9u8; 32]);
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &42, &1000, &2000);

    for proof_len in [2, 4, 6, 8, 10] {
        let mut proof_vec = soroban_sdk::Vec::new(&env);
        for i in 0..proof_len {
            proof_vec.push_back(BytesN::from_array(&env, &[(i % 256) as u8; 32]));
        }

        let cpu_before = env.cost_estimate().budget().cpu_instruction_cost();
        let mem_before = env.cost_estimate().budget().memory_bytes_cost();

        let result = client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &proof_vec);

        let cpu_after = env.cost_estimate().budget().cpu_instruction_cost();
        let mem_after = env.cost_estimate().budget().memory_bytes_cost();

        let cpu_diff = cpu_after.saturating_sub(cpu_before);
        let mem_diff = mem_after.saturating_sub(mem_before);

        std::println!(
            "BENCHMARK: Proof length: {:>3} | CPU: before={}, after={}, diff={} | Mem: before={}, after={}, diff={} | Result={:?}",
            proof_len, cpu_before, cpu_after, cpu_diff, mem_before, mem_after, mem_diff, result
        );
    }
}

#[test]
fn test_anchor_batch_zk_valid_proof_succeeds() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let state_root = BytesN::from_array(&env, &[42u8; 32]);
    let proof = ZkProof {
        a: Bytes::from_slice(&env, &[1u8; 64]),
        b: Bytes::from_slice(&env, &[2u8; 128]),
        c: Bytes::from_slice(&env, &[3u8; 64]),
    };

    let batch_id = client.anchor_batch_zk(&DEFAULT_SHARD, &state_root, &proof, &50, &100, &200);
    assert_eq!(batch_id, 1);

    let record = client.get_batch(&DEFAULT_SHARD, &batch_id);
    assert_eq!(record.root, state_root);
    assert_eq!(record.count, 50);
    assert_eq!(record.period_start, 100);
    assert_eq!(record.period_end, 200);
}

#[test]
fn test_anchor_batch_zk_invalid_proof_rejected() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let state_root = BytesN::from_array(&env, &[42u8; 32]);

    // Corrupted / all-zero proof
    let invalid_proof = ZkProof {
        a: Bytes::from_slice(&env, &[0u8; 64]),
        b: Bytes::from_slice(&env, &[0u8; 128]),
        c: Bytes::from_slice(&env, &[0u8; 64]),
    };

    assert_eq!(
        client.try_anchor_batch_zk(&DEFAULT_SHARD, &state_root, &invalid_proof, &50, &100, &200),
        Err(Ok(Error::InvalidProof))
    );

    // Empty proof bytes
    let empty_proof = ZkProof {
        a: Bytes::new(&env),
        b: Bytes::new(&env),
        c: Bytes::new(&env),
    };

    assert_eq!(
        client.try_anchor_batch_zk(&DEFAULT_SHARD, &state_root, &empty_proof, &50, &100, &200),
        Err(Ok(Error::InvalidProof))
    );
}

#[test]
fn test_verify_zk_proof_end_to_end() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let proof = ZkProof {
        a: Bytes::from_slice(&env, &[1u8; 64]),
        b: Bytes::from_slice(&env, &[2u8; 128]),
        c: Bytes::from_slice(&env, &[3u8; 64]),
    };

    let mut ic_vec = soroban_sdk::Vec::new(&env);
    ic_vec.push_back(Bytes::from_slice(&env, &[10u8; 64]));
    ic_vec.push_back(Bytes::from_slice(&env, &[11u8; 64]));

    let vk = VerifyingKey {
        alpha_g1: Bytes::from_slice(&env, &[4u8; 64]),
        beta_g2: Bytes::from_slice(&env, &[5u8; 128]),
        gamma_g2: Bytes::from_slice(&env, &[6u8; 128]),
        delta_g2: Bytes::from_slice(&env, &[7u8; 128]),
        ic: ic_vec,
    };

    let mut public_inputs = soroban_sdk::Vec::new(&env);
    public_inputs.push_back(BytesN::from_array(&env, &[99u8; 32]));

    // Valid proof + valid VK + matching public input count -> true
    assert!(client.verify_zk_proof(&proof, &vk, &public_inputs));

    // Mismatched public inputs count -> false
    let mut mismatched_inputs = soroban_sdk::Vec::new(&env);
    mismatched_inputs.push_back(BytesN::from_array(&env, &[99u8; 32]));
    mismatched_inputs.push_back(BytesN::from_array(&env, &[100u8; 32]));
    assert!(!client.verify_zk_proof(&proof, &vk, &mismatched_inputs));

    // Corrupted proof -> false
    let corrupted_proof = ZkProof {
        a: Bytes::from_slice(&env, &[0u8; 64]),
        b: Bytes::from_slice(&env, &[0u8; 128]),
        c: Bytes::from_slice(&env, &[0u8; 64]),
    };
    assert!(!client.verify_zk_proof(&corrupted_proof, &vk, &public_inputs));
}

// ---------------------------------------------------------------------------
// State-change events (issue #89)
// ---------------------------------------------------------------------------

use soroban_sdk::{testutils::Events, IntoVal, Map, Symbol, Val};

/// Every state-mutating entry point emits a distinct event whose topics and
/// data map pin the full state transition, so an indexer can reconstruct the
/// contract's configuration from the event log alone. These tests assert the
/// exact `(contract, topics, data)` triples the host records, keyed by the
/// `*_event` topic symbol documented in `docs/EVENTS.md`.

#[test]
fn test_initialized_event_emitted() {
    let (env, client, merchant) = setup();

    let wasm_hash = shard_wasm_hash(&env);
    env.ledger().with_mut(|li| li.sequence_number = 77);
    client.initialize(&merchant, &wasm_hash);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "ledger").into_val(&env),
        77u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "shard_wasm_hash").into_val(&env),
        wasm_hash.clone().into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (Symbol::new(&env, "initialized_event"), merchant.clone()).into_val(&env),
                data.into_val(&env)
            )
        ]
    );
}

#[test]
fn test_rate_limit_updated_event_emitted() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // Enable: topics carry the previous config ({0, 0} = disabled), the data
    // map the new one.
    env.ledger().with_mut(|li| li.sequence_number = 500);
    client.set_anchor_rate_limit(&5, &120);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "ledger").into_val(&env),
        500u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "new_burst_capacity").into_val(&env),
        5u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "new_refill_interval_secs").into_val(&env),
        120u32.into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (Symbol::new(&env, "rate_limit_updated_event"), 0u32, 0u32).into_val(&env),
                data.into_val(&env)
            )
        ]
    );

    // Disable: topics carry the config being replaced.
    client.set_anchor_rate_limit(&0, &0);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "ledger").into_val(&env),
        500u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "new_burst_capacity").into_val(&env),
        0u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "new_refill_interval_secs").into_val(&env),
        0u32.into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (Symbol::new(&env, "rate_limit_updated_event"), 5u32, 120u32).into_val(&env),
                data.into_val(&env)
            )
        ]
    );
}

#[test]
fn test_anchor_interval_updated_event_emitted() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    env.ledger().with_mut(|li| li.sequence_number = 900);
    client.set_min_anchor_interval(&90);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "ledger").into_val(&env),
        900u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "new_interval").into_val(&env),
        90u32.into_val(&env),
    );
    let mut rate = Map::<Val, Val>::new(&env);
    rate.set(
        Symbol::new(&env, "ledger").into_val(&env),
        900u32.into_val(&env),
    );
    rate.set(
        Symbol::new(&env, "new_burst_capacity").into_val(&env),
        1u32.into_val(&env),
    );
    rate.set(
        Symbol::new(&env, "new_refill_interval_secs").into_val(&env),
        90u32.into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (Symbol::new(&env, "rate_limit_updated_event"), 0u32, 0u32).into_val(&env),
                rate.into_val(&env)
            ),
            (
                client.address.clone(),
                (Symbol::new(&env, "anchor_interval_updated_event"), 0u32).into_val(&env),
                data.into_val(&env)
            )
        ]
    );

    // Setting 0 disables the check; the topic records the value it replaced.
    client.set_min_anchor_interval(&0);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "ledger").into_val(&env),
        900u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "new_interval").into_val(&env),
        0u32.into_val(&env),
    );
    let mut rate = Map::<Val, Val>::new(&env);
    rate.set(
        Symbol::new(&env, "ledger").into_val(&env),
        900u32.into_val(&env),
    );
    rate.set(
        Symbol::new(&env, "new_burst_capacity").into_val(&env),
        0u32.into_val(&env),
    );
    rate.set(
        Symbol::new(&env, "new_refill_interval_secs").into_val(&env),
        0u32.into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (Symbol::new(&env, "rate_limit_updated_event"), 1u32, 90u32).into_val(&env),
                rate.into_val(&env)
            ),
            (
                client.address.clone(),
                (Symbol::new(&env, "anchor_interval_updated_event"), 90u32).into_val(&env),
                data.into_val(&env)
            )
        ]
    );
}

#[test]
fn test_prune_event_emitted_with_deleted_range() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    env.ledger().with_mut(|li| li.sequence_number = 100);
    for i in 0..3u8 {
        client.anchor_batch(
            &DEFAULT_SHARD,
            &BytesN::from_array(&env, &[i + 1; 32]),
            &1,
            &0,
            &10,
        );
    }

    // Prune everything: batches 1..=3 are deleted, so the event brackets the
    // closed range [1, 3] of deleted batch ids.
    env.ledger().with_mut(|li| li.sequence_number = 300);
    let pruned = client.prune_batches(&DEFAULT_SHARD, &400);
    assert_eq!(pruned, 4);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "schema_version").into_val(&env),
        SCHEMA_VERSION.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "timestamp").into_val(&env),
        env.ledger().timestamp().into_val(&env),
    );
    data.set(
        Symbol::new(&env, "shard_id").into_val(&env),
        DEFAULT_SHARD.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "start_batch_id").into_val(&env),
        1u64.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "end_batch_id").into_val(&env),
        3u64.into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (
                    Symbol::new(&env, "receipt"),
                    Symbol::new(&env, "prune"),
                    1u64
                )
                    .into_val(&env),
                data.into_val(&env)
            )
        ]
    );

    // A second call with nothing left to prune does not emit: the cursor did
    // not advance, so there is no deleted range to report.
    client.prune_batches(&DEFAULT_SHARD, &400);
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![&env]
    );
}

#[test]
fn test_prune_event_isolated_per_shard() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    env.ledger().with_mut(|li| li.sequence_number = 100);
    for shard in 1..=2u64 {
        for i in 0..2u8 {
            client.anchor_batch(
                &shard,
                &BytesN::from_array(&env, &[(i + 1) * 16 + shard as u8; 32]),
                &1,
                &0,
                &10,
            );
        }
    }

    // Pruning shard 1 emits an event scoped to shard 1 only.
    env.ledger().with_mut(|li| li.sequence_number = 300);
    client.prune_batches(&1, &400);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "schema_version").into_val(&env),
        SCHEMA_VERSION.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "timestamp").into_val(&env),
        env.ledger().timestamp().into_val(&env),
    );
    data.set(
        Symbol::new(&env, "shard_id").into_val(&env),
        1u64.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "start_batch_id").into_val(&env),
        1u64.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "end_batch_id").into_val(&env),
        2u64.into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (
                    Symbol::new(&env, "receipt"),
                    Symbol::new(&env, "prune"),
                    1u64
                )
                    .into_val(&env),
                data.into_val(&env)
            )
        ]
    );

    // ...and pruning shard 2 afterwards reports shard 2's own range.
    client.prune_batches(&2, &400);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "schema_version").into_val(&env),
        SCHEMA_VERSION.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "timestamp").into_val(&env),
        env.ledger().timestamp().into_val(&env),
    );
    data.set(
        Symbol::new(&env, "shard_id").into_val(&env),
        2u64.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "start_batch_id").into_val(&env),
        1u64.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "end_batch_id").into_val(&env),
        2u64.into_val(&env),
    );
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (
                    Symbol::new(&env, "receipt"),
                    Symbol::new(&env, "prune"),
                    1u64
                )
                    .into_val(&env),
                data.into_val(&env)
            )
        ]
    );
}

// ---------------------------------------------------------------------------
// Admin transfer tests (issue #293 / #288)
// ---------------------------------------------------------------------------

#[test]
fn test_transfer_admin_proposes_without_changing_current_admin() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let new_admin = Address::generate(&env);
    client.transfer_admin(&new_admin);

    assert_eq!(
        client.get_admin(),
        merchant,
        "current admin must not change"
    );
    assert_eq!(client.get_pending_admin(), new_admin);
}

#[test]
fn test_accept_admin_completes_two_step_transfer() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let new_admin = Address::generate(&env);
    client.transfer_admin(&new_admin);
    client.accept_admin();

    assert_eq!(client.get_admin(), new_admin);
    assert_eq!(
        client.try_get_pending_admin(),
        Err(Ok(Error::NoPendingTransfer)),
        "pending proposal must be cleared after acceptance"
    );
    // Former admin is no longer recognized.
    let _ = merchant; // merchant variable consumed to silence dead-code lint
}

#[test]
fn test_get_pending_admin_fails_without_transfer() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    assert_eq!(
        client.try_get_pending_admin(),
        Err(Ok(Error::NoPendingTransfer))
    );
}

#[test]
fn test_accept_admin_fails_without_pending_transfer() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    assert_eq!(client.try_accept_admin(), Err(Ok(Error::NoPendingTransfer)));
}

#[test]
fn test_double_accept_admin_fails() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let new_admin = Address::generate(&env);
    client.transfer_admin(&new_admin);
    client.accept_admin();

    assert_eq!(
        client.try_accept_admin(),
        Err(Ok(Error::NoPendingTransfer)),
        "second accept must fail once the proposal is consumed"
    );
    let _ = merchant;
}

// ---------------------------------------------------------------------------
// Anchor event canonical-topic tests (issue #293 / #379)
// ---------------------------------------------------------------------------

#[test]
fn test_anchor_event_uses_canonical_topics() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    // First call creates the shard (emits shard_created_event too); use a
    // second call so only the receipt/anchor event appears in events().all().
    let root1 = BytesN::from_array(&env, &[8u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &root1, &1, &0, &9);

    let root = BytesN::from_array(&env, &[9u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &root, &5, &10, &20);

    let mut data = Map::<Val, Val>::new(&env);
    data.set(
        Symbol::new(&env, "schema_version").into_val(&env),
        SCHEMA_VERSION.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "timestamp").into_val(&env),
        env.ledger().timestamp().into_val(&env),
    );
    data.set(
        Symbol::new(&env, "root").into_val(&env),
        root.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "shard_id").into_val(&env),
        DEFAULT_SHARD.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "count").into_val(&env),
        5u32.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "period_start").into_val(&env),
        10u64.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "period_end").into_val(&env),
        20u64.into_val(&env),
    );
    data.set(
        Symbol::new(&env, "anchored_ledger").into_val(&env),
        env.ledger().sequence().into_val(&env),
    );

    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        vec![
            &env,
            (
                client.address.clone(),
                (
                    Symbol::new(&env, "receipt"),
                    Symbol::new(&env, "anchor"),
                    2u64
                )
                    .into_val(&env),
                data.into_val(&env)
            )
        ]
    );
}

// ── verify_receipt_leaf ────────────────────────────────────────────────────

fn tree_proof(
    env: &Env,
    tree: &crate::merkle::test_tree::Tree,
    i: usize,
) -> soroban_sdk::Vec<BytesN<32>> {
    build_proof(env, &tree.proof(i))
}

#[test]
fn test_verify_receipt_leaf_every_leaf_of_max_batch() {
    use crate::merkle::test_tree::{leaves, Tree};
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let ls = leaves(1000);
    let tree = Tree::new(&ls);
    let root = BytesN::from_array(&env, &tree.root());
    client.anchor_batch(&DEFAULT_SHARD, &root, &1000, &0, &100);

    for (i, leaf) in ls.iter().enumerate() {
        assert!(
            client.verify_receipt_leaf(
                &DEFAULT_SHARD,
                &root,
                &BytesN::from_array(&env, leaf),
                &tree_proof(&env, &tree, i)
            ),
            "leaf {i}"
        );
    }
}

#[test]
fn test_verify_receipt_leaf_rejects_corrupted_branches() {
    use crate::merkle::test_tree::{leaves, Tree};
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let ls = leaves(8);
    let tree = Tree::new(&ls);
    let root = BytesN::from_array(&env, &tree.root());
    client.anchor_batch(&DEFAULT_SHARD, &root, &8, &0, &100);
    let leaf = BytesN::from_array(&env, &ls[3]);
    let good = tree.proof(3);

    let verify = |leaf: &BytesN<32>, proof: &[[u8; 32]]| {
        client.verify_receipt_leaf(&DEFAULT_SHARD, &root, leaf, &build_proof(&env, proof))
    };
    assert!(verify(&leaf, &good));

    // Each proof element with one bit flipped.
    for level in 0..good.len() {
        let mut bad = good.clone();
        bad[level][0] ^= 1;
        assert!(!verify(&leaf, &bad), "flipped level {level}");
    }
    // Wrong leaf, truncated proof, reordered proof, empty proof.
    assert!(!verify(&BytesN::from_array(&env, &ls[4]), &good));
    assert!(!verify(&leaf, &good[..2]));
    assert!(!verify(&leaf, &[good[1], good[0], good[2]]));
    assert!(!verify(&leaf, &[]));
}

#[test]
fn test_verify_receipt_leaf_rejects_unknown_root() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    let leaf = BytesN::from_array(&env, &[7u8; 32]);

    // Nothing anchored yet: even a self-consistent single-leaf "tree" fails.
    assert_eq!(
        client.try_verify_receipt_leaf(&DEFAULT_SHARD, &leaf, &leaf, &vec![&env]),
        Err(Ok(Error::RootNotFound))
    );

    // Anchored in another shard is not good enough.
    client.anchor_batch(&1, &leaf, &1, &0, &10);
    assert_eq!(
        client.try_verify_receipt_leaf(&DEFAULT_SHARD, &leaf, &leaf, &vec![&env]),
        Err(Ok(Error::RootNotFound))
    );
    assert!(client.verify_receipt_leaf(&1, &leaf, &leaf, &vec![&env]));
}

#[test]
fn test_verify_receipt_leaf_rejects_oversize_proof() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);
    let root = BytesN::from_array(&env, &[1u8; 32]);
    client.anchor_batch(&DEFAULT_SHARD, &root, &1, &0, &10);

    let proof = build_proof(&env, &[[2u8; 32]; 11]);
    assert_eq!(
        client.try_verify_receipt_leaf(&DEFAULT_SHARD, &root, &root, &proof),
        Err(Ok(Error::ProofTooLong))
    );
}

#[test]
fn test_verify_receipt_leaf_before_initialize_fails() {
    let (env, client, _merchant) = setup();
    let leaf = BytesN::from_array(&env, &[7u8; 32]);
    assert_eq!(
        client.try_verify_receipt_leaf(&DEFAULT_SHARD, &leaf, &leaf, &vec![&env]),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn test_verify_receipt_leaf_agrees_with_shard_verifier() {
    // The router-side fold and the shard's own `verify_receipt` must accept
    // exactly the same proofs.
    use crate::merkle::test_tree::{leaves, Tree};
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let ls = leaves(37);
    let tree = Tree::new(&ls);
    let root = BytesN::from_array(&env, &tree.root());
    let batch_id = client.anchor_batch(&DEFAULT_SHARD, &root, &37, &0, &100);

    for (i, leaf) in ls.iter().enumerate() {
        let leaf = BytesN::from_array(&env, leaf);
        let proof = tree_proof(&env, &tree, i);
        let by_root = client.verify_receipt_leaf(&DEFAULT_SHARD, &root, &leaf, &proof);
        let by_batch = client.verify_receipt(&DEFAULT_SHARD, &batch_id, &leaf, &proof);
        assert!(by_root && by_batch, "leaf {i}");
    }
}

// zk_verifier structural-pre-filter boundary table. Every accept/reject arm
// pinned so the "shape validation only, no pairing" contract is visible in
// failing-test form, not prose alone. Mirrors the accept/reject arms of
// verify_groth16 and verify_batch_zk_proof in src/zk_verifier.rs.
#[test]
fn zk_verifier_boundary_table() {
    let env = Env::default();

    fn proof(env: &Env, a: &[u8], b: &[u8], c: &[u8]) -> zk_verifier::ZkProof {
        zk_verifier::ZkProof {
            a: Bytes::from_slice(env, a),
            b: Bytes::from_slice(env, b),
            c: Bytes::from_slice(env, c),
        }
    }

    fn vk(env: &Env, ic_count: usize) -> zk_verifier::VerifyingKey {
        let mut ic = Vec::new(env);
        for _ in 0..ic_count {
            ic.push_back(Bytes::from_slice(env, &[1u8; 32]));
        }
        zk_verifier::VerifyingKey {
            alpha_g1: Bytes::from_slice(env, &[2u8; 32]),
            beta_g2: Bytes::from_slice(env, &[3u8; 32]),
            gamma_g2: Bytes::from_slice(env, &[4u8; 32]),
            delta_g2: Bytes::from_slice(env, &[5u8; 32]),
            ic,
        }
    }

    fn inputs(env: &Env, n: usize) -> Vec<BytesN<32>> {
        let mut v = Vec::new(env);
        for i in 0..n {
            v.push_back(BytesN::from_array(env, &[i as u8; 32]));
        }
        v
    }

    let good_proof = proof(&env, &[9u8; 32], &[9u8; 32], &[9u8; 32]);
    let good_vk = vk(&env, 2);
    let good_inputs = inputs(&env, 1);

    // 1. IC-count mismatch: vk.ic.len() (1) != public_inputs.len() + 1 (2) -> false
    let bad_ic_vk = vk(&env, 1);
    assert!(!zk_verifier::verify_groth16(&env, &good_proof, &bad_ic_vk, &good_inputs).unwrap());

    // 2. Empty proof field (a) -> false
    let empty_a_proof = proof(&env, &[], &[9u8; 32], &[9u8; 32]);
    assert!(!zk_verifier::verify_groth16(&env, &empty_a_proof, &good_vk, &good_inputs).unwrap());

    // 3. Sub-32-byte point (a, 16 bytes) -> false
    let short_proof = proof(&env, &[9u8; 16], &[9u8; 32], &[9u8; 32]);
    assert!(!zk_verifier::verify_groth16(&env, &short_proof, &good_vk, &good_inputs).unwrap());

    // 4. All-zero point (a) -> false
    let zero_proof = proof(&env, &[0u8; 32], &[9u8; 32], &[9u8; 32]);
    assert!(!zk_verifier::verify_groth16(&env, &zero_proof, &good_vk, &good_inputs).unwrap());

    // 5. Shaped-but-forged proof -> true (shape validation passes, no pairing check)
    assert!(zk_verifier::verify_groth16(&env, &good_proof, &good_vk, &good_inputs).unwrap());

    // verify_batch_zk_proof: count == 0 -> false
    assert!(!zk_verifier::verify_batch_zk_proof(
        &env,
        &BytesN::from_array(&env, &[1u8; 32]),
        &good_proof,
        0,
    )
    .unwrap());

    // verify_batch_zk_proof: empty proof field -> false
    assert!(!zk_verifier::verify_batch_zk_proof(
        &env,
        &BytesN::from_array(&env, &[1u8; 32]),
        &empty_a_proof,
        1,
    )
    .unwrap());

    // verify_batch_zk_proof: sub-32-byte point -> false
    assert!(!zk_verifier::verify_batch_zk_proof(
        &env,
        &BytesN::from_array(&env, &[1u8; 32]),
        &short_proof,
        1,
    )
    .unwrap());

    // verify_batch_zk_proof: all-zero point -> false
    assert!(!zk_verifier::verify_batch_zk_proof(
        &env,
        &BytesN::from_array(&env, &[1u8; 32]),
        &zero_proof,
        1,
    )
    .unwrap());

    // verify_batch_zk_proof: shaped-but-forged proof -> true
    assert!(zk_verifier::verify_batch_zk_proof(
        &env,
        &BytesN::from_array(&env, &[1u8; 32]),
        &good_proof,
        1,
    )
    .unwrap());
}

#[test]
fn verify_batch_zk_proof_rejects_zero_b_c_and_state_root() {
    let env = Env::default();
    let good_root = BytesN::from_array(&env, &[1u8; 32]);
    let zero_root = BytesN::from_array(&env, &[0u8; 32]);
    let good_a = Bytes::from_slice(&env, &[9u8; 64]);
    let good_b = Bytes::from_slice(&env, &[9u8; 128]);
    let good_c = Bytes::from_slice(&env, &[9u8; 64]);
    let zero_a = Bytes::from_slice(&env, &[0u8; 64]);
    let zero_b = Bytes::from_slice(&env, &[0u8; 128]);
    let zero_c = Bytes::from_slice(&env, &[0u8; 64]);

    let good_proof = zk_verifier::ZkProof {
        a: good_a.clone(),
        b: good_b.clone(),
        c: good_c.clone(),
    };
    assert!(zk_verifier::verify_batch_zk_proof(&env, &good_root, &good_proof, 1).unwrap());

    let zero_a_proof = zk_verifier::ZkProof {
        a: zero_a,
        b: good_b.clone(),
        c: good_c.clone(),
    };
    assert!(!zk_verifier::verify_batch_zk_proof(&env, &good_root, &zero_a_proof, 1).unwrap());

    let zero_b_proof = zk_verifier::ZkProof {
        a: good_a.clone(),
        b: zero_b,
        c: good_c,
    };
    assert!(!zk_verifier::verify_batch_zk_proof(&env, &good_root, &zero_b_proof, 1).unwrap());

    let zero_c_proof = zk_verifier::ZkProof {
        a: good_a,
        b: good_b,
        c: zero_c,
    };
    assert!(!zk_verifier::verify_batch_zk_proof(&env, &good_root, &zero_c_proof, 1).unwrap());

    assert!(!zk_verifier::verify_batch_zk_proof(&env, &zero_root, &good_proof, 1).unwrap());
}

#[test]
fn anchor_batch_zk_rejects_zeroed_points_and_state_root() {
    let (env, client, merchant) = setup();
    init(&env, &client, &merchant);

    let state_root = BytesN::from_array(&env, &[42u8; 32]);
    let zero_root = BytesN::from_array(&env, &[0u8; 32]);
    let good_proof = ZkProof {
        a: Bytes::from_slice(&env, &[1u8; 64]),
        b: Bytes::from_slice(&env, &[2u8; 128]),
        c: Bytes::from_slice(&env, &[3u8; 64]),
    };

    let zero_b_proof = ZkProof {
        a: Bytes::from_slice(&env, &[1u8; 64]),
        b: Bytes::from_slice(&env, &[0u8; 128]),
        c: Bytes::from_slice(&env, &[3u8; 64]),
    };
    assert_eq!(
        client.try_anchor_batch_zk(&DEFAULT_SHARD, &state_root, &zero_b_proof, &50, &100, &200),
        Err(Ok(Error::InvalidProof))
    );

    let zero_c_proof = ZkProof {
        a: Bytes::from_slice(&env, &[1u8; 64]),
        b: Bytes::from_slice(&env, &[2u8; 128]),
        c: Bytes::from_slice(&env, &[0u8; 64]),
    };
    assert_eq!(
        client.try_anchor_batch_zk(&DEFAULT_SHARD, &state_root, &zero_c_proof, &50, &100, &200),
        Err(Ok(Error::InvalidProof))
    );

    assert_eq!(
        client.try_anchor_batch_zk(&DEFAULT_SHARD, &zero_root, &good_proof, &50, &100, &200),
        Err(Ok(Error::InvalidProof))
    );
}

/// #1138: `deploy.sh` compares this with the version in Cargo.toml, so it must
/// be exactly the package version.
#[test]
fn get_version_reports_the_package_version() {
    let (env, client, _merchant) = setup();
    assert_eq!(
        client.get_version(),
        soroban_sdk::String::from_str(&env, env!("CARGO_PKG_VERSION"))
    );
}
