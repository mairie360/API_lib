//! The public keys of `JWT_PUBLIC_KEY` are parsed once per value of the variable, not on every
//! authenticated request, and a new value is still picked up. Own binary: every test changes
//! process-wide variables through `temp_env`, which serialises them.
use std::sync::Arc;

use mairie360_api_lib::jwt_manager::{
    decode_jwt, generate_session_jwt, session_public_keys, shared_session_public_keys,
    SessionKeyError,
};
use mairie360_api_lib::test_setup::http_setup::{test_jwt_private_key, TEST_JWT_PUBLIC_KEY};

/// A public key that does not match the committed test private key.
const OTHER_PUBLIC_KEY: &str = "-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAtZHz1BNkijjkLJlnK9l7vikDl0aivrmbwllpT68Lnss=
-----END PUBLIC KEY-----
";

fn with_public_key<R>(public: Option<&str>, f: impl FnOnce() -> R) -> R {
    temp_env::with_vars(
        [
            ("JWT_PUBLIC_KEY", public),
            ("JWT_PRIVATE_KEY", None),
            ("JWT_TIMEOUT", Some("3600")),
        ],
        f,
    )
}

fn token_signed_with_test_key() -> String {
    let private = test_jwt_private_key();
    temp_env::with_vars(
        [
            ("JWT_PUBLIC_KEY", Some(TEST_JWT_PUBLIC_KEY)),
            ("JWT_PRIVATE_KEY", Some(private.as_str())),
            ("JWT_TIMEOUT", Some("3600")),
        ],
        || generate_session_jwt("42", "Admin", None).unwrap(),
    )
}

#[test]
fn mair_1335_same_value_is_parsed_once() {
    with_public_key(Some(TEST_JWT_PUBLIC_KEY), || {
        let first = shared_session_public_keys().unwrap();
        let second = shared_session_public_keys().unwrap();
        assert!(
            Arc::ptr_eq(&first, &second),
            "the keys were parsed again for an unchanged JWT_PUBLIC_KEY"
        );
        assert_eq!(first.len(), 1);
    });
}

#[test]
fn mair_1335_new_value_is_picked_up() {
    let test_kid = with_public_key(Some(TEST_JWT_PUBLIC_KEY), || {
        shared_session_public_keys().unwrap()[0].kid().to_string()
    });
    let other_kid = with_public_key(Some(OTHER_PUBLIC_KEY), || {
        shared_session_public_keys().unwrap()[0].kid().to_string()
    });
    assert_ne!(test_kid, other_kid);
    let both = format!("{TEST_JWT_PUBLIC_KEY}{OTHER_PUBLIC_KEY}");
    with_public_key(Some(&both), || {
        assert_eq!(shared_session_public_keys().unwrap().len(), 2);
    });
}

#[test]
fn mair_1335_unset_and_malformed_values_are_not_cached_as_valid_keys() {
    with_public_key(None, || {
        assert!(shared_session_public_keys().unwrap().is_empty());
        assert!(session_public_keys().unwrap().is_empty());
    });
    with_public_key(Some("not a pem"), || {
        assert_eq!(
            shared_session_public_keys().err(),
            Some(SessionKeyError::InvalidPublicKey)
        );
        // Same answer from the cache.
        assert_eq!(
            shared_session_public_keys().err(),
            Some(SessionKeyError::InvalidPublicKey)
        );
    });
    with_public_key(Some(TEST_JWT_PUBLIC_KEY), || {
        assert_eq!(shared_session_public_keys().unwrap().len(), 1);
    });
}

#[test]
fn mair_1335_tokens_are_still_checked_against_the_current_keys() {
    let token = token_signed_with_test_key();
    with_public_key(Some(TEST_JWT_PUBLIC_KEY), || {
        assert_eq!(decode_jwt(&token).unwrap().user_id(), "42");
        // Served from the cache the second time: same answer.
        assert_eq!(decode_jwt(&token).unwrap().user_id(), "42");
    });
    // The key was rotated away: the cached keys of the old value must not verify the token.
    with_public_key(Some(OTHER_PUBLIC_KEY), || {
        assert!(decode_jwt(&token).is_err());
    });
    with_public_key(None, || {
        assert!(decode_jwt(&token).is_err());
    });
}

#[test]
fn mair_1335_copy_matches_shared_keys() {
    with_public_key(Some(TEST_JWT_PUBLIC_KEY), || {
        let shared = shared_session_public_keys().unwrap();
        let copy = session_public_keys().unwrap();
        assert_eq!(copy.len(), shared.len());
        assert_eq!(copy[0].kid(), shared[0].kid());
    });
}
