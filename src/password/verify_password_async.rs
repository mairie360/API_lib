use actix_web::web;

use super::{error::PasswordError, verify_password};

/// Whether `password` matches the argon2id PHC string `hash`, checked on actix's blocking thread
/// pool (MAIR-474, moved from the APIs in MAIR-1245), see [`super::hash_password_async`].
///
/// # Errors
///
/// [`PasswordError::InvalidHash`] when `hash` is not a valid PHC string, and
/// [`PasswordError::HashFailed`] when the blocking pool is shut down.
pub async fn verify_password_async(password: &str, hash: &str) -> Result<bool, PasswordError> {
    let (password, hash) = (password.to_owned(), hash.to_owned());
    web::block(move || verify_password(&password, &hash))
        .await
        .map_err(|e| {
            tracing::error!("Password verification task failed: {e}");
            PasswordError::HashFailed
        })?
}
