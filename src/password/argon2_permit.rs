use std::sync::LazyLock;

use tokio::sync::{Semaphore, SemaphorePermit};

/// Most argon2 hashes or verifications a process runs at once.
///
/// One argon2id operation with the default parameters holds about 19 MiB. The blocking pool of
/// actix runs up to 512 threads, so a burst (ten backup codes hashed for each of several
/// concurrent second-factor confirmations) used to need hundreds of MiB and got the API pod
/// OOM-killed under a 384 MiB limit. With this bound the hashing memory stays near 80 MiB; the
/// callers past it wait their turn.
pub const MAX_CONCURRENT_ARGON2: usize = 4;

static ARGON2_PERMITS: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(MAX_CONCURRENT_ARGON2));

/// Waits for one of the [`MAX_CONCURRENT_ARGON2`] slots of argon2 work, released when the permit
/// is dropped. The semaphore is never closed, so this never fails.
pub(super) async fn argon2_permit() -> SemaphorePermit<'static> {
    ARGON2_PERMITS
        .acquire()
        .await
        .expect("the argon2 semaphore is never closed")
}

/// Slots of argon2 work free right now (tests).
#[must_use]
pub fn available_argon2_permits() -> usize {
    ARGON2_PERMITS.available_permits()
}
