//! MAIR-1290: `Redis::incr_window` counts attempts atomically, under the chart's ACL, so concurrent
//! requests (or replicas) can never overspend a budget, and every window still expires.

use mairie360_api_lib::redis::redis_interface::Redis;
use mairie360_api_lib::test_setup::redis_setup::start_acl_redis_container;
use redis::Commands;
use std::collections::BTreeSet;

#[tokio::test]
async fn mair_1290_concurrent_hits_each_get_a_distinct_count_under_the_acl() {
    let (_node, config) = start_acl_redis_container().await;
    let core = Redis::with_key_prefix(&config.url_as("core-api"), Some("core-api"));

    // Every task is spawned before the first await, so the twenty hits really race.
    let hits: Vec<_> = (0..20)
        .map(|_| {
            let core = core.clone();
            tokio::spawn(async move { core.incr_window("attempts/token", 60).await.unwrap() })
        })
        .collect();
    let mut counts = BTreeSet::new();
    for hit in hits {
        let window = hit.await.unwrap();
        assert!((1..=60).contains(&window.remaining_seconds), "{window:?}");
        counts.insert(window.count);
    }
    assert_eq!(
        counts,
        (1..=20).collect::<BTreeSet<_>>(),
        "no hit is lost or counted twice"
    );

    let mut admin = redis::Client::open(config.url_as("admin"))
        .unwrap()
        .get_connection()
        .unwrap();
    let ttl: i64 = admin.ttl("core-api:attempts/token").unwrap();
    assert!((1..=60).contains(&ttl), "the window expires, ttl = {ttl}");
}

#[tokio::test]
async fn mair_1290_a_new_window_starts_at_one_once_the_previous_one_closed() {
    let (_node, config) = start_acl_redis_container().await;
    let core = Redis::with_key_prefix(&config.url_as("core-api"), Some("core-api"));

    assert_eq!(core.incr_window("short", 1).await.unwrap().count, 1);
    assert_eq!(core.incr_window("short", 1).await.unwrap().count, 2);
    tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
    let window = core.incr_window("short", 1).await.unwrap();
    assert_eq!(window.count, 1);
    assert_eq!(window.remaining_seconds, 1);
}

#[tokio::test]
async fn mair_1290_a_window_without_time_to_live_is_refused() {
    let (_node, config) = start_acl_redis_container().await;
    let core = Redis::with_key_prefix(&config.url_as("core-api"), Some("core-api"));

    assert!(core.incr_window("never", 0).await.is_err());
    assert!(!core.key_exist("never").await.unwrap());
}
