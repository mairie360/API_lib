//! The pool is read without a lock, and while Postgres does not answer every query fails on its
//! own within the acquire timeout instead of waiting behind another query's connection attempt.
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mairie360_api_lib::database::db_interface::Database;
use mairie360_api_lib::database::{DbPoolConfig, DB_POOL_ACQUIRE_TIMEOUT};

/// A TCP server that accepts connections and never answers: a Postgres that hangs.
fn silent_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let held: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            held.lock().unwrap().push(stream);
        }
    });
    format!("postgres://user:password@127.0.0.1:{port}/db?sslmode=disable")
}

#[test]
fn mair_1336_pool_options_bound_the_wait_for_a_connection() {
    let options = DbPoolConfig::default().pool_options();
    assert_eq!(options.get_acquire_timeout(), DB_POOL_ACQUIRE_TIMEOUT);
    assert!(DB_POOL_ACQUIRE_TIMEOUT <= Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mair_1336_queries_fail_fast_and_in_parallel_while_postgres_hangs() {
    let url = silent_server();
    // The startup connection times out: the pool is then created lazily.
    let database = Database::new(&url).await;
    assert!(!database.is_connected().await);
    assert_eq!(database.pool_size().await, 0);

    let started = Instant::now();
    let pings: Vec<_> = (0..8)
        .map(|_| {
            let database = database.clone();
            tokio::spawn(async move { database.ping().await })
        })
        .collect();
    for ping in pings {
        assert!(ping.await.unwrap().is_err());
    }
    let elapsed = started.elapsed();
    // Serialised behind one lock, 8 attempts would take 8 times the timeout.
    assert!(
        elapsed < DB_POOL_ACQUIRE_TIMEOUT * 2 + Duration::from_secs(2),
        "8 concurrent queries took {elapsed:?}: they waited for one another"
    );
}

#[tokio::test]
async fn mair_1336_an_unreachable_database_does_not_block_the_pool_reads() {
    // Nothing listens on this port: connections are refused at once.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let database = Database::new(&format!(
        "postgres://user:password@127.0.0.1:{port}/db?sslmode=disable"
    ))
    .await;
    let started = Instant::now();
    assert!(database.ping().await.is_err());
    assert_eq!(database.pool_size().await, 0);
    assert!(started.elapsed() < DB_POOL_ACQUIRE_TIMEOUT + Duration::from_secs(2));
}
