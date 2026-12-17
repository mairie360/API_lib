use argon2::{
    password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier},
    Algorithm, Argon2, Params, Version,
};
use mairie360_api_lib::password::{
    error::PasswordError, hash_password, is_hashed, verify_password,
};

/**
 * This module contains tests for the password module.
 * It tests argon2id hashing, verification, and detection of already-hashed values.
 * These are pure functions and do not need the shared Docker test database.
 */
#[cfg(test)]
mod password_tests {
    use super::*;

    #[test]
    fn test_hash_password_produces_argon2id_phc_string() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(
            hash.starts_with("$argon2id$"),
            "Hash does not use the argon2id PHC format: {hash}"
        );
    }

    #[test]
    fn test_hash_password_uses_a_unique_salt_each_time() {
        let first = hash_password("same password").unwrap();
        let second = hash_password("same password").unwrap();
        assert_ne!(
            first, second,
            "Hashing the same password twice should yield different salts/hashes"
        );
    }

    #[test]
    fn test_verify_password_succeeds_for_the_matching_password() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert_eq!(
            verify_password("correct horse battery staple", &hash),
            Ok(true),
            "Verification should succeed for the password that was hashed"
        );
    }

    #[test]
    fn test_verify_password_fails_for_a_wrong_password() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert_eq!(
            verify_password("wrong password", &hash),
            Ok(false),
            "Verification should fail for a password that was not hashed"
        );
    }

    #[test]
    fn test_verify_password_rejects_a_non_argon2id_value() {
        let result = verify_password("any password", "not a phc hash");
        assert_eq!(
            result,
            Err(PasswordError::InvalidHash),
            "A value that isn't a valid PHC string must be rejected, never compared in clear"
        );
    }

    #[test]
    fn test_is_hashed_detects_argon2id_values() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(
            is_hashed(&hash),
            "A freshly produced argon2id hash should be detected as hashed"
        );
    }

    #[test]
    fn test_is_hashed_rejects_plaintext_values() {
        assert!(
            !is_hashed("plaintext-password"),
            "A plaintext value must never be reported as already hashed"
        );
        assert!(
            !is_hashed(""),
            "An empty value must never be reported as already hashed"
        );
    }

    // The hashes are computed in reused buffers (`pooled_argon2_buffers`), not by `argon2`'s
    // `PasswordHasher`: they must stay the very same PHC strings, so that the hashes already
    // stored and the other services (the authentication API) keep verifying them.

    #[test]
    fn test_hash_password_gives_the_phc_string_argon2_gives_for_the_same_salt() {
        let ours = hash_password("correct horse battery staple").unwrap();
        let parsed = PasswordHash::new(&ours).unwrap();
        let salt = parsed.salt.expect("the hash carries its salt");
        let theirs = Argon2::default()
            .hash_password_with_salt(b"correct horse battery staple", &salt)
            .unwrap()
            .to_string();
        assert_eq!(ours, theirs);
        assert!(ours.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
    }

    #[test]
    fn test_argon2_verifies_a_hash_of_this_crate() {
        let hash = hash_password("correct horse battery staple").unwrap();
        let parsed = PasswordHash::new(&hash).unwrap();
        assert!(Argon2::default()
            .verify_password(b"correct horse battery staple", &parsed)
            .is_ok());
        assert!(Argon2::default()
            .verify_password(b"wrong password", &parsed)
            .is_err());
    }

    #[test]
    fn test_verify_password_accepts_a_hash_made_by_argon2() {
        let hash = Argon2::default()
            .hash_password(b"correct horse battery staple")
            .unwrap()
            .to_string();
        assert_eq!(
            verify_password("correct horse battery staple", &hash),
            Ok(true)
        );
        assert_eq!(verify_password("wrong password", &hash), Ok(false));
    }

    #[test]
    fn test_verify_password_reads_the_parameters_of_the_hash() {
        // Another size than the pooled one: verified in a buffer of its own.
        let params = Params::new(64, 1, 1, None).unwrap();
        let hash = Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password(b"short memory")
            .unwrap()
            .to_string();
        assert_eq!(verify_password("short memory", &hash), Ok(true));
        assert_eq!(verify_password("other", &hash), Ok(false));
    }

    #[test]
    fn test_verify_password_refuses_a_hash_without_output() {
        let hash = hash_password("correct horse battery staple").unwrap();
        let without_output = &hash[..hash.rfind('$').unwrap()];
        assert_eq!(
            verify_password("correct horse battery staple", without_output),
            Ok(false)
        );
    }

    #[test]
    fn test_verify_password_refuses_a_hash_whose_output_was_changed() {
        let hash = hash_password("correct horse battery staple").unwrap();
        // First character of the output: all six of its bits are part of the hash.
        let start = hash.rfind('$').unwrap() + 1;
        let first = if hash[start..].starts_with('A') {
            "B"
        } else {
            "A"
        };
        let tampered = format!("{}{first}{}", &hash[..start], &hash[start + 1..]);
        assert_eq!(
            verify_password("correct horse battery staple", &tampered),
            Ok(false)
        );
    }
}
