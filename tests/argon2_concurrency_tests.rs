//! A burst of argon2 work never runs more than `MAX_CONCURRENT_ARGON2` operations at once: each
//! holds about 19 MiB, and an unbounded burst (ten backup codes per second-factor confirmation)
//! got an API OOM-killed under its 384 MiB limit.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use mairie360_api_lib::password::{
    available_argon2_permits, hash_password_async, pooled_argon2_buffers, verify_password_async,
    MAX_CONCURRENT_ARGON2,
};

#[actix_web::test]
async fn a_burst_of_hashes_holds_at_most_the_bound_at_once() {
    assert_eq!(available_argon2_permits(), MAX_CONCURRENT_ARGON2);
    let done = Arc::new(AtomicBool::new(false));
    let peak = Arc::new(AtomicUsize::new(0));
    let sampler = {
        let (done, peak) = (done.clone(), peak.clone());
        actix_web::rt::spawn(async move {
            while !done.load(Ordering::SeqCst) {
                let in_use = MAX_CONCURRENT_ARGON2 - available_argon2_permits();
                peak.fetch_max(in_use, Ordering::SeqCst);
                actix_web::rt::time::sleep(Duration::from_millis(2)).await;
            }
        })
    };

    // Three times the bound, hashed and then verified all at once.
    let codes: Vec<String> = (0..MAX_CONCURRENT_ARGON2 * 3)
        .map(|i| format!("code-{i}"))
        .collect();
    let hashes =
        futures_util::future::try_join_all(codes.iter().map(|code| hash_password_async(code)))
            .await
            .expect("every hash succeeds");
    let checks = futures_util::future::try_join_all(
        codes
            .iter()
            .zip(&hashes)
            .map(|(code, hash)| verify_password_async(code, hash)),
    )
    .await
    .expect("every verification succeeds");
    done.store(true, Ordering::SeqCst);
    sampler.await.unwrap();

    assert!(checks.into_iter().all(|ok| ok));
    // The work went through the slots (all of them were taken) and never beyond them.
    assert_eq!(peak.load(Ordering::SeqCst), MAX_CONCURRENT_ARGON2);
    assert_eq!(available_argon2_permits(), MAX_CONCURRENT_ARGON2);
    // Their memory is kept for the next operations, never more buffers than the slots.
    let pooled = pooled_argon2_buffers();
    assert!(
        (1..=MAX_CONCURRENT_ARGON2).contains(&pooled),
        "{pooled} buffers kept, expected 1 to {MAX_CONCURRENT_ARGON2}"
    );
}
