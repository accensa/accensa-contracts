//! Parity between the incremental Merkle tree and the ADR-001 batch tree
//! (issue #1069).
//!
//! The incremental frontier root ([`incremental_merkle::compute_root`] /
//! [`IncrementalTree::root`]) must equal the batch root of the same leaves for
//! every odd leaf count, and [`receipt_anchor::merkle::fold_proof`] must fold a
//! valid ADR-001 proof to that same root. These tests check every count from 1
//! through 35 with randomized 32-byte leaves, a proptest over randomized odd
//! counts, and the canonical five-leaf SDK vector.

extern crate std;

use proptest::prelude::*;
use receipt_anchor::incremental_merkle::{compute_root, empty, hash_pair, insert, IncrementalTree};
use receipt_anchor::merkle::fold_proof;
use sha2::{Digest, Sha256};
use soroban_sdk::{BytesN, Env, Vec};
use std::vec::Vec as StdVec;

/// One node level of a reference ADR-001 batch tree.
struct BatchTree {
    levels: StdVec<StdVec<[u8; 32]>>,
}

impl BatchTree {
    /// Build the ADR-001 tree: sorted-pair SHA-256, duplicating the last node
    /// at every odd level.
    fn new(leaves: &[[u8; 32]]) -> Self {
        assert!(!leaves.is_empty());
        let mut levels = std::vec![leaves.to_vec()];
        while levels.last().unwrap().len() > 1 {
            let mut level = levels.last().unwrap().clone();
            if level.len() % 2 == 1 {
                level.push(*level.last().unwrap());
            }
            let next: StdVec<[u8; 32]> = level
                .chunks(2)
                .map(|pair| hash_pair(&pair[0], &pair[1]))
                .collect();
            levels.push(next);
        }
        BatchTree { levels }
    }

    fn root(&self) -> [u8; 32] {
        self.levels.last().unwrap()[0]
    }

    /// Inclusion proof for `leaf_index` as a Soroban `Vec`, ready for
    /// [`fold_proof`].
    fn proof(&self, env: &Env, mut leaf_index: usize) -> Vec<BytesN<32>> {
        let mut proof = Vec::new(env);
        for level in &self.levels[..self.levels.len() - 1] {
            let sibling_index = leaf_index ^ 1;
            // At an odd level the final node is paired with itself.
            let sibling = if sibling_index < level.len() {
                level[sibling_index]
            } else {
                level[leaf_index]
            };
            proof.push_back(BytesN::from_array(env, &sibling));
            leaf_index /= 2;
        }
        proof
    }
}

/// Deterministic xorshift64* generator for reproducible randomized leaves.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn next_leaf(&mut self) -> [u8; 32] {
        let mut leaf = [0u8; 32];
        for chunk in leaf.chunks_mut(8) {
            chunk.copy_from_slice(&self.next_u64().to_le_bytes());
        }
        leaf
    }
}

fn sha(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// Assert that the incremental tree built from `leaves` agrees with the
/// ADR-001 batch root and that `fold_proof` reproduces that root for every
/// leaf.
fn assert_parity(env: &Env, leaves: &[[u8; 32]]) {
    let mut tree: IncrementalTree = empty(env);
    for (i, leaf) in leaves.iter().enumerate() {
        let encoded = BytesN::from_array(env, leaf);
        let index = insert(&mut tree, env, &encoded).expect("insert within depth limit");
        assert_eq!(index, i as u64);
        assert_eq!(tree.count, i as u64 + 1);
        assert_eq!(
            tree.root.to_array(),
            compute_root(&tree.frontier, tree.count),
            "compute_root disagrees with insert at {} leaves",
            i + 1
        );
    }

    let reference = BatchTree::new(leaves);
    assert_eq!(
        tree.root.to_array(),
        reference.root(),
        "incremental root disagrees with ADR-001 batch root at {} leaves",
        leaves.len()
    );

    for (i, leaf) in leaves.iter().enumerate() {
        let proof = reference.proof(env, i);
        assert_eq!(
            fold_proof(*leaf, &proof),
            tree.root.to_array(),
            "fold_proof disagrees with incremental root at {} leaves, leaf {i}",
            leaves.len()
        );
    }
}

#[test]
fn incremental_root_matches_fold_proof_for_every_count_one_to_thirty_five() {
    let env = Env::default();
    let mut rng = Rng(0xACC3_4A5A_0000_1069);
    let all: StdVec<[u8; 32]> = (0..35).map(|_| rng.next_leaf()).collect();

    for n in 1..=35 {
        assert_parity(&env, &all[..n]);
    }
}

#[test]
fn odd_leaf_counts_without_adjacent_pairs_still_match_batch_root() {
    let env = Env::default();
    let mut rng = Rng(0x0DD1_0DD1_0000_1069);

    // Odd counts exercise the self-paired final node at every level.
    for n in (1..=35).step_by(2) {
        let leaves: StdVec<[u8; 32]> = (0..n).map(|_| rng.next_leaf()).collect();
        assert_parity(&env, &leaves);
    }
}

#[test]
fn incremental_tree_matches_canonical_adr001_vector() {
    let env = Env::default();
    let leaves: StdVec<[u8; 32]> = (0..5)
        .map(|i| sha(std::format!("accensa-edge-5-{i}").as_bytes()))
        .collect();

    let expected: [u8; 32] = [
        0x10, 0xef, 0x69, 0x1d, 0xb1, 0xdb, 0xc4, 0x9b, 0x95, 0xf3, 0x8f, 0xee, 0xf2, 0x01, 0xfa,
        0x5d, 0x26, 0xec, 0x7e, 0xf8, 0x51, 0xfc, 0x81, 0x8c, 0x04, 0x1f, 0xbd, 0x6c, 0x8a, 0x83,
        0x46, 0xf1,
    ];

    let mut tree = empty(&env);
    for leaf in &leaves {
        insert(&mut tree, &env, &BytesN::from_array(&env, leaf)).unwrap();
    }
    assert_eq!(tree.root.to_array(), expected);
    assert_eq!(tree.root.to_array(), BatchTree::new(&leaves).root());

    let reference = BatchTree::new(&leaves);
    for (i, leaf) in leaves.iter().enumerate() {
        let proof = reference.proof(&env, i);
        assert_eq!(fold_proof(*leaf, &proof), expected, "leaf {i}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn prop_randomized_odd_leaf_counts_match_fold_proof(
        n_odd in 1usize..=18,
        leaves in prop::collection::vec(any::<[u8; 32]>(), 35),
    ) {
        let env = Env::default();
        let n = 2 * n_odd - 1;
        assert_parity(&env, &leaves[..n]);
    }

    #[test]
    fn prop_randomized_leaf_counts_one_to_thirty_five_match_fold_proof(
        n in 1usize..=35,
        leaves in prop::collection::vec(any::<[u8; 32]>(), 35),
    ) {
        let env = Env::default();
        assert_parity(&env, &leaves[..n]);
    }
}
