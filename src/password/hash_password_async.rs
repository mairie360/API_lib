use actix_web::web;

use super::{argon2_permit::argon2_permit, error::PasswordError, hash_password};

/// Argon2id hash of `password`, computed on actix's blocking thread pool (MAIR-474, moved from the
/// APIs in MAIR-1245).
///
/// An argon2id hash costs tens of milliseconds of CPU on purpose. Run inline in a handler, it
/// blocks the actix worker thread and every request queued on it. Call this (and
/// [`super::verify_password_async`]) from async code, never [`hash_password`] directly.
///
/// # Errors
///
/// [`PasswordError::HashFailed`] when hashing fails or the blocking pool is shut down.
pub async fn hash_password_async(password: &str) -> Result<String, PasswordError> {
    let password = password.to_owned();
    // At most MAX_CONCURRENT_ARGON2 argon2 operations hold their memory at once.
    let _permit = argon2_permit().await;
    web::block(move || hash_password(&password))
        .await
        .map_err(|e| {
            tracing::error!("Password hashing task failed: {e}");
            PasswordError::HashFailed
        })?
}
