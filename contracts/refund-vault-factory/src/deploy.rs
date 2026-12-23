//! CREATE2-style deterministic vault deployments (issue #472).
//!
//! The counter-derived salt family used by [`crate::RefundVaultFactory::deploy_vault`]
//! guarantees *stability* for a merchant but not *predictability*: the address
//! of the next vault cannot be known until the counter advances. This module
//! adds a second, balanced deployment path keyed to the two participants of an
//! escrow:
//!
//! - the salt is `sha256(len ‖ buyer ‖ len ‖ merchant)` (`participant_salt`, with
//!   each address length-prefixed), a pure
//!   function of the escrow itself, not of any mutable counter;
//! - the vault address is therefore `deployer.with_current_contract(salt)
//!   .deployed_address()` (`predict_address`), reproducible off-chain *before*
//!   the factory ever deploys.
//!
//! A buyer and merchant can thus agree on an escrow address ahead of time
//! (e.g. to pre-fund it) and the factory's later `deploy_for_participants`
//! call lands on exactly that address. Reusing an already-deployed
//! participant pair reverts with the normal [`crate::Error::SaltCollision`]
//! guard.

use soroban_sdk::{xdr::ToXdr, Address, Bytes, BytesN, Env};

/// Salt for an escrow between `buyer` and `merchant`: the SHA-256 hash of a
/// length-prefixed encoding of the two addresses' XDR bytes.
///
/// Encoding, in one line:
/// `sha256(u32_be(len(buyer_xdr)) ‖ buyer_xdr ‖ u32_be(len(merchant_xdr)) ‖ merchant_xdr)`.
///
/// Each field carries its own length, so the input can only be split one way
/// no matter how long an address encoding is (see [`encode_participants`]).
/// Binding the hash to the XDR bytes (rather than raw key bytes) keeps it
/// stable across the address formats Soroban supports (Ed25519, contracts,
/// muxed). SHA-256 and the deployer derivation are unchanged from #472.
///
/// **Compatibility:** this changes the salt, and therefore the predicted vault
/// address, for every `(buyer, merchant)` pair compared with the earlier bare
/// concatenation. Addresses predicted under the old encoding must be
/// re-derived with [`predict_address`] before anything is pre-funded. The
/// counter-based salt path is untouched.
pub(crate) fn participant_salt(env: &Env, buyer: &Address, merchant: &Address) -> BytesN<32> {
    let input = encode_participants(
        env,
        &buyer.clone().to_xdr(env),
        &merchant.clone().to_xdr(env),
    );
    env.crypto().sha256(&input).into()
}

/// Length-prefixed encoding of two byte strings: each is preceded by its
/// length as a big-endian `u32`, so `("ab", "c")` and `("a", "bc")` encode
/// differently, where plain concatenation gives `"abc"` for both.
fn encode_participants(env: &Env, first: &Bytes, second: &Bytes) -> Bytes {
    let mut buf = Bytes::new(env);
    buf.extend_from_array(&first.len().to_be_bytes());
    buf.append(first);
    buf.extend_from_array(&second.len().to_be_bytes());
    buf.append(second);
    buf
}

/// The deterministic address a vault for `(buyer, merchant)` will land on,
/// without deploying anything: `with_current_contract(participant_salt)
/// .deployed_address()`.
///
/// Because a deployment address is a pure function of the deploying contract
/// (the factory) and the salt, and the salt here is itself a pure function of
/// the participants, `(factory, buyer, merchant)` uniquely determines the
/// vault address.
pub(crate) fn predict_address(env: &Env, buyer: &Address, merchant: &Address) -> Address {
    env.deployer()
        .with_current_contract(participant_salt(env, buyer, merchant))
        .deployed_address()
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::Env;

    #[test]
    fn participant_salt_is_stable() {
        let env = Env::default();
        let buyer = Address::generate(&env);
        let merchant = Address::generate(&env);

        let a = participant_salt(&env, &buyer, &merchant);
        let b = participant_salt(&env, &buyer, &merchant);
        assert_eq!(
            a, b,
            "salt must be deterministic for identical participants"
        );
    }

    #[test]
    fn participant_salt_depends_on_both_parties_and_order() {
        let env = Env::default();
        let buyer = Address::generate(&env);
        let merchant = Address::generate(&env);

        let switched = participant_salt(&env, &merchant, &buyer);
        let original = participant_salt(&env, &buyer, &merchant);
        assert_ne!(
            switched, original,
            "participant order must bind to the salt"
        );

        let other = Address::generate(&env);
        let with_other = participant_salt(&env, &buyer, &other);
        assert_ne!(
            with_other, original,
            "changing a party must change the salt"
        );
    }

    #[test]
    fn length_prefix_separates_splits_that_concatenate_alike() {
        let env = Env::default();
        let (ab, c) = (
            Bytes::from_slice(&env, b"ab"),
            Bytes::from_slice(&env, b"c"),
        );
        let (a, bc) = (
            Bytes::from_slice(&env, b"a"),
            Bytes::from_slice(&env, b"bc"),
        );

        // The old encoding, a bare concatenation, cannot tell the pairs apart.
        let mut old_one = ab.clone();
        old_one.append(&c);
        let mut old_two = a.clone();
        old_two.append(&bc);
        assert_eq!(old_one, old_two);
        assert_eq!(
            env.crypto().sha256(&old_one).to_bytes(),
            env.crypto().sha256(&old_two).to_bytes()
        );

        // The length-prefixed encoding can.
        let one = encode_participants(&env, &ab, &c);
        let two = encode_participants(&env, &a, &bc);
        assert_ne!(one, two);
        assert_ne!(
            env.crypto().sha256(&one).to_bytes(),
            env.crypto().sha256(&two).to_bytes()
        );
    }

    #[test]
    fn encoding_layout_is_len_value_len_value() {
        let env = Env::default();
        let out = encode_participants(
            &env,
            &Bytes::from_slice(&env, b"ab"),
            &Bytes::from_slice(&env, b"c"),
        );
        let expected = Bytes::from_slice(&env, &[0, 0, 0, 2, b'a', b'b', 0, 0, 0, 1, b'c']);
        assert_eq!(out, expected);
    }
}
