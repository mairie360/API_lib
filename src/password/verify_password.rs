use argon2::{password_hash::phc::PasswordHash, Algorithm, Params, Version};

use super::{argon2_compute::compute_hash, error::PasswordError};

/// Checks that `password` matches the argon2id `hash` (PHC string `$argon2id$...`, as produced
/// by [`super::hash_password`]).
///
/// The hash is recomputed with the algorithm, version, parameters and salt the PHC string names,
/// in a reused buffer, and compared in constant time, as `argon2`'s `PasswordVerifier` does.
///
/// Only call it on a value for which [`super::is_hashed`] is true: on a password still stored in
/// clear text (accounts migrated from the old schema), parsing fails with
/// [`PasswordError::InvalidHash`] instead of comparing in clear text.
///
/// # Errors
///
/// Returns [`PasswordError::InvalidHash`] if `hash` is not a valid argon2id PHC string.
pub fn verify_password(password: &str, hash: &str) -> Result<bool, PasswordError> {
    let parsed_hash = PasswordHash::new(hash).map_err(|_| PasswordError::InvalidHash)?;
    let (Some(salt), Some(expected)) = (&parsed_hash.salt, &parsed_hash.hash) else {
        return Ok(false);
    };
    let Ok(algorithm) = Algorithm::try_from(parsed_hash.algorithm.as_str()) else {
        return Ok(false);
    };
    let Ok(version) = parsed_hash
        .version
        .map_or_else(|| Ok(Version::default()), Version::try_from)
    else {
        return Ok(false);
    };
    let Ok(params) = Params::try_from(&parsed_hash) else {
        return Ok(false);
    };

    Ok(
        compute_hash(algorithm, version, params, password.as_bytes(), salt)
            .ok()
            .and_then(|computed| computed.hash)
            // `Output`'s equality is constant-time.
            .is_some_and(|computed| &computed == expected),
    )
}
