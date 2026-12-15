use std::sync::Arc;

use crate::redis::error::RedisError;
pub use crate::redis::window_count::WindowCount;
use deadpool_redis::{Config, Connection, Pool, PoolError, Runtime};
use redis::{AsyncCommands, FromRedisValue, ToSingleRedisArg};
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub enum RedisParam {
    Text(String),
    I64(i64),
    I32(i32),
    Bytes(Vec<u8>),
}

/// Redis client of an API (cache-aside of [`SmartDatabase`](crate::smart_db::SmartDatabase),
/// one-time tokens...).
///
/// # Key prefix (MAIR-267)
///
/// Every key passed to the public methods is prefixed with `<role>:`, because the Redis ACL of
/// the platform only lets each API role touch `~<role>:*` (Deploiment chart). The role is, in
/// order (see [`resolve_key_prefix`]):
/// 1. `REDIS_KEY_PREFIX`, when set and not empty (explicit override);
/// 2. the username of `REDIS_URL` (`redis://core-api:<password>@redis:6379`);
/// 3. `REDIS_USERNAME`.
///
/// Without any of them (local Redis without ACL) keys are sent **unprefixed**, as before: a dev
/// Redis without users has no role to scope keys to, and keeping the historical keys avoids
/// breaking local stacks. Callers never add the prefix themselves.
///
/// The only unprefixed keys are the shared JWT revocation list (`revoked:<sid>`), reachable only
/// through [`crate::jwt_manager::revoke_session`] / [`crate::jwt_manager::is_session_revoked`].
///
/// Commands used: `GET`, `SET` (with `EX` / `NX` options), `DEL`, `EXISTS`, `EXPIRE`, plus
/// `INCR` and `TTL` for [`Self::incr_window`], the ones the chart's `aclCommands` grant. `SETEX` is **not** granted and must not be used.
///
/// # Every key expires (MAIR-499)
///
/// There is no write without a time to live: [`Self::set_ex`] and [`Self::secure_set_ex`] are
/// the only writes, and a TTL of 0 is refused. A key that never expires would keep its personal
/// data forever (sessions, one-time tokens, cached rows). Writing without one does not compile:
///
/// ```compile_fail
/// # fn write(redis: &mairie360_api_lib::redis::redis_interface::Redis) {
/// # // nosemgrep: gdpr-rust-redis-write-without-ttl (the example that must not compile)
/// let _ = redis.set("key", "value");
/// # }
/// ```
#[derive(Clone)]
pub struct Redis {
    inner: Arc<RedisInner>,
}

struct RedisInner {
    redis_url: String,
    key_prefix: Option<String>,
    /// Namespace put in front of the shared revocation keys. Always `None` in production, where
    /// every API reads the same `revoked:<sid>`; the isolated clients of the tests set it
    /// (`test_setup::redis_setup::isolated_redis`) so that two tests never revoke each other's
    /// sessions.
    shared_key_namespace: Option<String>,
    pool: Mutex<Option<Pool>>,
}

/// Username in a `redis://user:password@host:port` URL, if any.
fn username_from_url(redis_url: &str) -> Option<String> {
    let (_, rest) = redis_url.split_once("://")?;
    let (userinfo, _) = rest.rsplit_once('@')?;
    let username = userinfo.split(':').next().unwrap_or_default();
    (!username.is_empty()).then(|| username.to_string())
}

/// Key prefix (role) for `redis_url`, following the order documented on [`Redis`].
#[must_use]
pub fn resolve_key_prefix(redis_url: &str) -> Option<String> {
    let non_empty = |value: String| (!value.is_empty()).then_some(value);
    std::env::var("REDIS_KEY_PREFIX")
        .ok()
        .and_then(non_empty)
        .or_else(|| username_from_url(redis_url))
        .or_else(|| std::env::var("REDIS_USERNAME").ok().and_then(non_empty))
}

/// Key read by [`Redis::ping`]: its value does not matter, only the round-trip does.
const READINESS_PROBE_KEY: &str = "readiness-probe";

impl Redis {
    /// Client for `redis_url`, with the key prefix resolved from the environment
    /// ([`resolve_key_prefix`]).
    #[must_use]
    pub fn new(redis_url: &str) -> Self {
        Self::with_key_prefix(redis_url, resolve_key_prefix(redis_url).as_deref())
    }

    /// Client for `redis_url` with an explicit key prefix (`None` = keys sent verbatim).
    #[must_use]
    pub fn with_key_prefix(redis_url: &str, key_prefix: Option<&str>) -> Self {
        let redis_cfg = Config::from_url(redis_url);
        let redis_pool = match redis_cfg.create_pool(Some(Runtime::Tokio1)) {
            Ok(pool) => Some(pool),
            Err(e) => {
                tracing::error!(error = %e, "Failed to connect to Redis");
                None
            }
        };
        Self {
            inner: Arc::new(RedisInner {
                redis_url: redis_url.to_string(),
                key_prefix: key_prefix
                    .filter(|prefix| !prefix.is_empty())
                    .map(str::to_string),
                shared_key_namespace: None,
                pool: Mutex::new(redis_pool),
            }),
        }
    }

    /// The role prefix applied to every key, without the `:` separator.
    #[must_use]
    pub fn key_prefix(&self) -> Option<&str> {
        self.inner.key_prefix.as_deref()
    }

    /// The key actually sent to Redis for `key`: `<prefix>:<key>`, or `key` without prefix.
    #[must_use]
    pub fn full_key(&self, key: &str) -> String {
        self.inner
            .key_prefix
            .as_ref()
            .map_or_else(|| key.to_string(), |prefix| format!("{prefix}:{key}"))
    }

    pub async fn is_connected(&self) -> bool {
        self.inner.pool.lock().await.is_some()
    }

    async fn get_pool(&self) -> Result<Pool, PoolError> {
        let mut guard = self.inner.pool.lock().await;
        if let Some(pool) = &*guard {
            return Ok(pool.clone());
        }

        // Connexion paresseuse si le pool est vide
        let redis_cfg = Config::from_url(&self.inner.redis_url);
        let pool = match redis_cfg.create_pool(Some(Runtime::Tokio1)) {
            Ok(pool) => pool,
            Err(e) => {
                tracing::error!(error = %e, "Failed to connect to Redis");
                return Err(PoolError::Closed);
            }
        };

        *guard = Some(pool.clone());
        drop(guard);
        Ok(pool)
    }

    async fn connection(&self) -> Result<Connection, RedisError> {
        let pool = self
            .get_pool()
            .await
            .map_err(|e| RedisError::Pool(e.to_string()))?;
        pool.get()
            .await
            .map_err(|e| RedisError::Pool(e.to_string()))
    }

    // --- Raw commands on full keys (already prefixed, or the shared revocation keys) ---

    async fn raw_get<T: FromRedisValue>(&self, full_key: &str) -> Result<T, RedisError> {
        let mut conn = self.connection().await?;
        conn.get(full_key)
            .await
            .map_err(|e| RedisError::Driver(e.to_string()))
    }

    /// `SET full_key value EX seconds [NX]`. Returns whether the key was written (always `true`
    /// without `NX`). `SET` with options, not `SETEX`: only `SET` is granted by the ACL.
    async fn raw_set_ex<V>(
        &self,
        full_key: &str,
        value: V,
        seconds: u64,
        only_if_absent: bool,
    ) -> Result<bool, RedisError>
    where
        V: ToSingleRedisArg + Send + Sync,
    {
        if seconds == 0 {
            return Err(RedisError::Value(
                "a time to live must be at least 1 second".to_string(),
            ));
        }
        let mut conn = self.connection().await?;
        // The EX option is added on the next line, always (MAIR-499).
        // nosemgrep: gdpr-rust-redis-write-without-ttl
        let mut cmd = redis::cmd("SET");
        cmd.arg(full_key).arg(value).arg("EX").arg(seconds);
        if only_if_absent {
            cmd.arg("NX");
        }
        // `OK` when written, nil when `NX` found the key.
        let reply: Option<String> = cmd
            .query_async(&mut conn)
            .await
            .map_err(|e| RedisError::Driver(e.to_string()))?;
        Ok(reply.is_some())
    }

    async fn raw_delete(&self, full_key: &str) -> Result<(), RedisError> {
        let mut conn = self.connection().await?;
        conn.del::<_, ()>(full_key)
            .await
            .map_err(|e| RedisError::Driver(e.to_string()))
    }

    async fn raw_expire(&self, full_key: &str, seconds: u64) -> Result<(), RedisError> {
        let mut conn = self.connection().await?;
        conn.expire::<_, ()>(full_key, i64::try_from(seconds).unwrap_or(i64::MAX))
            .await
            .map_err(|e| RedisError::Driver(e.to_string()))
    }

    async fn raw_exists(&self, full_key: &str) -> Result<bool, RedisError> {
        let mut conn = self.connection().await?;
        conn.exists(full_key)
            .await
            .map_err(|e| RedisError::Driver(e.to_string()))
    }

    // --- Shared, unprefixed keys: crate-private, for the revocation list only ---

    /// Client whose shared revocation keys live under `namespace` (tests only: see
    /// [`RedisInner::shared_key_namespace`]), on top of the key prefix `namespace`.
    pub(crate) fn with_isolated_shared_keys(redis_url: &str, namespace: &str) -> Self {
        let mut client = Self::with_key_prefix(redis_url, Some(namespace));
        if let Some(inner) = Arc::get_mut(&mut client.inner) {
            inner.shared_key_namespace = Some(namespace.to_string());
        }
        client
    }

    fn shared_key(&self, shared_key: &str) -> String {
        self.inner.shared_key_namespace.as_ref().map_or_else(
            || shared_key.to_string(),
            |namespace| format!("{namespace}:{shared_key}"),
        )
    }

    /// `SET key value EX seconds` on a key **not** prefixed with the role.
    pub(crate) async fn set_ex_shared<V>(
        &self,
        shared_key: &str,
        value: V,
        seconds: u64,
    ) -> Result<(), RedisError>
    where
        V: ToSingleRedisArg + Send + Sync,
    {
        self.raw_set_ex(&self.shared_key(shared_key), value, seconds, false)
            .await
            .map(|_| ())
    }

    /// `EXISTS key` on a key **not** prefixed with the role.
    pub(crate) async fn exists_shared(&self, shared_key: &str) -> Result<bool, RedisError> {
        self.raw_exists(&self.shared_key(shared_key)).await
    }

    /// `SET key value EX seconds NX` on a key **not** prefixed with the role. Returns whether the
    /// key was written.
    pub(crate) async fn set_ex_nx_shared<V>(
        &self,
        shared_key: &str,
        value: V,
        seconds: u64,
    ) -> Result<bool, RedisError>
    where
        V: ToSingleRedisArg + Send + Sync,
    {
        self.raw_set_ex(&self.shared_key(shared_key), value, seconds, true)
            .await
    }

    /// `GET key` on a key **not** prefixed with the role (`None` when absent).
    pub(crate) async fn get_shared(&self, shared_key: &str) -> Result<Option<String>, RedisError> {
        self.raw_get(&self.shared_key(shared_key)).await
    }

    // --- Public API: every key is prefixed with the role ---

    /// # Errors
    ///
    /// Renvoie `RedisError::Pool` si aucune connexion ne peut être obtenue et
    /// `RedisError::Driver` si Redis rejette la commande.
    pub async fn get<T>(&self, key: &str) -> Result<T, RedisError>
    where
        T: FromRedisValue,
    {
        self.raw_get(&self.full_key(key)).await
    }

    /// Sets `key` to `value` with a time to live of `seconds`, atomically (`SET key value EX
    /// seconds`), overwriting any previous value.
    ///
    /// # Errors
    ///
    /// Returns `RedisError::Value` when `seconds` is 0, `RedisError::Pool` when no connection can
    /// be obtained and `RedisError::Driver` when Redis rejects the command.
    pub async fn set_ex<V>(&self, key: &str, value: V, seconds: u64) -> Result<(), RedisError>
    where
        V: ToSingleRedisArg + Send + Sync,
    {
        self.raw_set_ex(&self.full_key(key), value, seconds, false)
            .await
            .map(|_| ())
    }

    /// Sets `key` to `value` with a time to live of `seconds` only if `key` does not exist
    /// (`SET key value EX seconds NX`, atomic). Returns whether the key was written.
    ///
    /// # Errors
    ///
    /// Returns `RedisError::Value` when `seconds` is 0, `RedisError::Pool` when no connection can
    /// be obtained and `RedisError::Driver` when Redis rejects the command.
    pub async fn secure_set_ex<V>(
        &self,
        key: &str,
        value: V,
        seconds: u64,
    ) -> Result<bool, RedisError>
    where
        V: ToSingleRedisArg + Send + Sync,
    {
        self.raw_set_ex(&self.full_key(key), value, seconds, true)
            .await
    }

    /// # Errors
    ///
    /// Renvoie `RedisError::Pool` si aucune connexion ne peut être obtenue et
    /// `RedisError::Driver` si Redis rejette la commande.
    pub async fn delete(&self, key: &str) -> Result<(), RedisError> {
        self.raw_delete(&self.full_key(key)).await
    }

    /// # Errors
    ///
    /// Renvoie `RedisError::Pool` si aucune connexion ne peut être obtenue et
    /// `RedisError::Driver` si Redis rejette la commande.
    pub async fn expire(&self, key: &str, seconds: u64) -> Result<(), RedisError> {
        self.raw_expire(&self.full_key(key), seconds).await
    }

    /// # Errors
    ///
    /// Renvoie `RedisError::Pool` si aucune connexion ne peut être obtenue et
    /// `RedisError::Driver` si Redis rejette la commande.
    pub async fn key_exist(&self, key: &str) -> Result<bool, RedisError> {
        self.raw_exists(&self.full_key(key)).await
    }

    /// One round-trip to Redis (readiness, MAIR-423). `EXISTS` on a key of the role's own prefix
    /// rather than `PING`, which the chart's ACL does not grant.
    ///
    /// # Errors
    ///
    /// Returns a [`RedisError`] when no connection can be obtained or the command fails.
    pub async fn ping(&self) -> Result<(), RedisError> {
        self.key_exist(READINESS_PROBE_KEY).await.map(|_| ())
    }

    /// `GET key`, `None` when the key does not exist (a single command, no `EXISTS` race).
    ///
    /// # Errors
    ///
    /// Returns `RedisError::Pool` when no connection can be obtained and `RedisError::Driver`
    /// when Redis rejects the command or the value cannot be read as `T`.
    pub async fn secure_get<T>(&self, key: &str) -> Result<Option<T>, RedisError>
    where
        T: FromRedisValue,
    {
        self.raw_get::<Option<T>>(&self.full_key(key)).await
    }

    /// Deletes `key`; a missing key is not an error (`DEL` is idempotent).
    ///
    /// # Errors
    ///
    /// Returns `RedisError::Pool` when no connection can be obtained and `RedisError::Driver`
    /// when Redis rejects the command.
    pub async fn secure_delete(&self, key: &str) -> Result<(), RedisError> {
        self.raw_delete(&self.full_key(key)).await
    }

    /// Counts one hit on the fixed window `key` and returns the hits counted so far in that window
    /// with the seconds left before it closes ([`WindowCount`]).
    ///
    /// The window is created with its time to live (`SET key 0 EX seconds NX`), then counted with
    /// `INCR`, which Redis runs atomically: concurrent callers (other requests, other replicas)
    /// each get a distinct count, so a budget can never be overspent by racing requests, unlike a
    /// read-modify-write. `INCR` keeps the time to live; if the window expired between the two
    /// commands, `INCR` recreated it without one and the window gets `seconds` again, so the key
    /// still expires (MAIR-499).
    ///
    /// Needs `INCR` and `TTL` in the chart's `aclCommands` on top of the commands listed on
    /// [`Redis`].
    ///
    /// # Errors
    ///
    /// Returns `RedisError::Value` when `seconds` is 0, `RedisError::Pool` when no connection can
    /// be obtained and `RedisError::Driver` when Redis rejects a command.
    pub async fn incr_window(&self, key: &str, seconds: u64) -> Result<WindowCount, RedisError> {
        let full_key = self.full_key(key);
        self.raw_set_ex(&full_key, 0_i64, seconds, true).await?;
        let mut conn = self.connection().await?;
        let count: i64 = redis::cmd("INCR")
            .arg(&full_key)
            .query_async(&mut conn)
            .await
            .map_err(|e| RedisError::Driver(e.to_string()))?;
        let ttl: i64 = redis::cmd("TTL")
            .arg(&full_key)
            .query_async(&mut conn)
            .await
            .map_err(|e| RedisError::Driver(e.to_string()))?;
        let remaining = match ttl {
            // The window is live; under a second left reads 0, which must not move its deadline.
            0.. => u64::try_from(ttl).unwrap_or(seconds).max(1),
            // Recreated by `INCR` after the window expired, without a time to live: repaired on
            // the connection already held, so a full pool cannot make this wait for a second one.
            -1 => {
                conn.expire::<_, ()>(&full_key, i64::try_from(seconds).unwrap_or(i64::MAX))
                    .await
                    .map_err(|e| RedisError::Driver(e.to_string()))?;
                seconds
            }
            // The window closed between `INCR` and `TTL`: the next hit starts a new one.
            _ => 1,
        };
        Ok(WindowCount {
            count: u64::try_from(count).unwrap_or(0),
            remaining_seconds: remaining,
        })
    }

    /// Sets the time to live of `key`; a missing key is left alone (`EXPIRE` is a no-op on it).
    ///
    /// # Errors
    ///
    /// Returns `RedisError::Pool` when no connection can be obtained and `RedisError::Driver`
    /// when Redis rejects the command.
    pub async fn secure_expire(&self, key: &str, seconds: u64) -> Result<(), RedisError> {
        self.raw_expire(&self.full_key(key), seconds).await
    }
}

#[cfg(test)]
mod tests {
    use super::username_from_url;

    #[test]
    fn username_is_read_from_the_url() {
        assert_eq!(
            username_from_url("redis://core-api:s3cr%40t@redis:6379"),
            Some("core-api".to_string())
        );
        assert_eq!(
            username_from_url("redis://core-api@redis:6379/0"),
            Some("core-api".to_string())
        );
        assert_eq!(username_from_url("redis://:password@redis:6379"), None);
        assert_eq!(username_from_url("redis://redis:6379"), None);
        assert_eq!(username_from_url(""), None);
    }
}
