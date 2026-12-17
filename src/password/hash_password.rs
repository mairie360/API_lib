use argon2::{password_hash::try_generate_salt, Algorithm, Params, Version};

use super::{argon2_compute::compute_hash, error::PasswordError};

/// Hashes `password` with argon2id and the default parameters (m = 19 MiB, t = 2, p = 1) and a
/// random 16-byte salt, as a PHC string (`$argon2id$v=19$...`).
///
/// The work runs in a reused buffer (see [`super::pooled_argon2_buffers`]); the result is the
/// one `Argon2::default().hash_password` gives.
///
/// # Errors
///
/// Returns [`PasswordError::HashFailed`] if no salt can be drawn or hashing fails.
pub fn hash_password(password: &str) -> Result<String, PasswordError> {
    let salt = try_generate_salt().map_err(|_| PasswordError::HashFailed)?;
    compute_hash(
        Algorithm::default(),
        Version::default(),
        Params::default(),
        password.as_bytes(),
        &salt,
    )
    .map(|hash| hash.to_string())
    .map_err(|_| PasswordError::HashFailed)
}
