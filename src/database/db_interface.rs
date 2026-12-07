use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use sqlx::postgres::PgArguments;
use sqlx::{Arguments, PgPool};
use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use uuid::Uuid;

use crate::database::error::DbError;
use crate::database::pool_config::DbPoolConfig;

/// A bound parameter, whose `Debug` hides the text and IP values (MAIR-290).
///
/// Every view that derives `Debug` holds its parameters, and a view logged with `?` must not
/// print the e-mail, name, token or address it was built with. Ids, numbers, booleans and dates
/// stay readable.
#[derive(Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum QueryParam {
    I32(i32),
    I64(i64),
    Bool(bool),
    Text(String),
    Uuid(Uuid),
    DateTime(DateTime<Utc>),
    IpAddr(IpAddr),
    OptionI32(Option<i32>),
}

impl std::fmt::Debug for QueryParam {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::I32(v) => f.debug_tuple("I32").field(v).finish(),
            Self::I64(v) => f.debug_tuple("I64").field(v).finish(),
            Self::Bool(v) => f.debug_tuple("Bool").field(v).finish(),
            Self::Text(v) => write!(f, "Text(<{} chars>)", v.chars().count()),
            Self::Uuid(v) => f.debug_tuple("Uuid").field(v).finish(),
            Self::DateTime(v) => f.debug_tuple("DateTime").field(v).finish(),
            Self::IpAddr(_) => write!(f, "IpAddr(<hidden>)"),
            Self::OptionI32(v) => f.debug_tuple("OptionI32").field(v).finish(),
        }
    }
}

impl QueryParam {
    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::Text`.
    #[must_use]
    pub fn as_text(&self) -> &str {
        match self {
            Self::Text(s) => s,
            _ => panic!("Expected Text, got {self:?}"),
        }
    }

    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::I32`.
    #[must_use]
    pub fn as_i32(&self) -> i32 {
        match self {
            Self::I32(v) => *v,
            _ => panic!("Expected I32, got {self:?}"),
        }
    }

    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::I64`.
    #[must_use]
    pub fn as_i64(&self) -> i64 {
        match self {
            Self::I64(v) => *v,
            _ => panic!("Expected I64, got {self:?}"),
        }
    }

    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::Bool`.
    #[must_use]
    pub fn as_bool(&self) -> bool {
        match self {
            Self::Bool(v) => *v,
            _ => panic!("Expected Bool, got {self:?}"),
        }
    }

    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::Uuid`.
    #[must_use]
    pub fn as_uuid(&self) -> Uuid {
        match self {
            Self::Uuid(v) => *v,
            _ => panic!("Expected Uuid, got {self:?}"),
        }
    }

    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::DateTime`.
    #[must_use]
    pub fn as_datetime(&self) -> DateTime<Utc> {
        match self {
            Self::DateTime(v) => *v,
            _ => panic!("Expected DateTime, got {self:?}"),
        }
    }

    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::IpAddr`.
    #[must_use]
    pub fn as_ipaddr(&self) -> IpAddr {
        match self {
            Self::IpAddr(v) => *v,
            _ => panic!("Expected IpAddr, got {self:?}"),
        }
    }

    /// # Panics
    ///
    /// Panique si le paramètre n'est pas de la variante `QueryParam::OptionI32`.
    #[must_use]
    pub fn as_option_i32(&self) -> Option<i32> {
        match self {
            Self::OptionI32(v) => *v,
            _ => panic!("Expected OptionI32, got {self:?}"),
        }
    }
}

/// Converts an API id (`u64`) to an `INT4` SQL id.
///
/// Values above `i32::MAX` saturate instead of wrapping: `as i32` would turn `2^32 + 1` into
/// `1`, the id of another row. For ids coming from a request, prefer [`super::SqlId`] (refused
/// before the handler) or [`super::try_id_to_sql`] (an error instead of `i32::MAX`).
#[must_use]
pub fn id_to_sql(id: u64) -> i32 {
    i32::try_from(id).unwrap_or(i32::MAX)
}

/// Convertit un identifiant SQL `INT4` en identifiant d'API (`u64`) ; une valeur négative donne `0`.
#[must_use]
pub fn id_from_sql(id: i32) -> u64 {
    u64::try_from(id).unwrap_or_default()
}

/// API id (`u64`) as an `INT8` parameter, saturated at `i64::MAX` like [`id_to_sql`] (MAIR-1245,
/// moved from the APIs).
#[must_use]
pub fn id_to_sql_i64(id: u64) -> i64 {
    i64::try_from(id).unwrap_or(i64::MAX)
}

/// An `INT8` id read from Postgres as an API id; a negative value gives `0`.
#[must_use]
pub fn id_from_sql_i64(id: i64) -> u64 {
    u64::try_from(id).unwrap_or_default()
}

// Le trait que l'API va implémenter sur ses DTOs
pub trait ApiRequestDto: DeserializeOwned {
    fn query_sql(&self) -> &'static str;
    fn query_params(&self) -> &[QueryParam];
    fn cache_key(&self) -> Option<String> {
        None
    }
    /// Time to live of the cached row, in seconds (MAIR-499: no Redis key without one).
    /// [`DEFAULT_CACHE_TTL_SECONDS`] unless the view needs another; 0 disables the cache write.
    fn cache_ttl(&self) -> u64 {
        DEFAULT_CACHE_TTL_SECONDS
    }
    /// The [`ReadCache`](crate::smart_db::ReadCache) namespaces this view's write makes stale
    /// (MAIR-524). [`SmartDatabase`](crate::smart_db::SmartDatabase) gives each one a new
    /// generation after the query succeeds (after `commit()` inside a transaction), whether it
    /// runs through `execute` or a `fetch_*` (`INSERT … RETURNING`). Empty for reads.
    fn invalidated_read_caches(&self) -> &'static [&'static str] {
        &[]
    }
}

/// Default time to live of a row cached by [`crate::smart_db::SmartDatabase`] (MAIR-499).
pub const DEFAULT_CACHE_TTL_SECONDS: u64 = 300;

fn build_arguments(params: &[QueryParam]) -> Result<PgArguments, DbError> {
    let mut args = PgArguments::default();

    for param in params {
        match param {
            QueryParam::I32(v) => {
                args.add(*v).map_err(|e| DbError::Internal(e.to_string()))?;
            }
            QueryParam::I64(v) => {
                args.add(*v).map_err(|e| DbError::Internal(e.to_string()))?;
            }
            QueryParam::Text(v) => {
                args.add(v.clone())
                    .map_err(|e| DbError::Internal(e.to_string()))?;
            }
            QueryParam::Bool(v) => {
                args.add(*v).map_err(|e| DbError::Internal(e.to_string()))?;
            }
            QueryParam::Uuid(v) => {
                args.add(*v).map_err(|e| DbError::Internal(e.to_string()))?;
            }
            QueryParam::DateTime(v) => {
                args.add(*v).map_err(|e| DbError::Internal(e.to_string()))?;
            }
            QueryParam::IpAddr(v) => {
                args.add(*v).map_err(|e| DbError::Internal(e.to_string()))?;
            }
            QueryParam::OptionI32(v) => {
                args.add(*v).map_err(|e| DbError::Internal(e.to_string()))?;
            }
        }
    }

    Ok(args)
}

/// Delay between two connection attempts of [`Database::connect_with_retry`].
const CONNECT_RETRY_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct Database {
    inner: Arc<DatabaseInner>,
}

struct DatabaseInner {
    database_url: String,
    pool_config: DbPoolConfig,
    /// Set once, then read without any lock: `PgPool` is a cheap handle shared by every request.
    pool: OnceLock<PgPool>,
}

/// A cell already holding `pool`.
fn pool_cell(pool: PgPool) -> OnceLock<PgPool> {
    let cell = OnceLock::new();
    let _ = cell.set(pool);
    cell
}

impl Database {
    /// Opens the pool sized by [`DbPoolConfig::from_env`]. When Postgres is unreachable, the pool
    /// is created lazily instead: each query then tries to connect on its own (bounded by
    /// [`DB_POOL_ACQUIRE_TIMEOUT`](super::DB_POOL_ACQUIRE_TIMEOUT)) and the pool recovers as soon as
    /// Postgres answers, without any query waiting behind another one's connection attempt.
    pub async fn new(database_url: &str) -> Self {
        let pool_config = DbPoolConfig::from_env();
        let pool = match pool_config.pool_options().connect(database_url).await {
            Ok(pool) => pool_cell(pool),
            Err(e) => {
                tracing::error!(error = %e, "Failed to connect to the database");
                pool_config
                    .pool_options()
                    .connect_lazy(database_url)
                    .map_or_else(|_| OnceLock::new(), pool_cell)
            }
        };
        Self {
            inner: Arc::new(DatabaseInner {
                database_url: database_url.to_string(),
                pool_config,
                pool,
            }),
        }
    }

    /// Whether the pool holds at least one open connection. Kept `async` for the callers.
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
    pub async fn is_connected(&self) -> bool {
        self.inner.pool.get().is_some_and(|pool| pool.size() > 0)
    }

    /// Connects to Postgres, retrying every second until `timeout` has elapsed (MAIR-423): the
    /// database may start after the API (compose stack, rollout), but an API that never reaches
    /// it must not start and look healthy. The pool is sized by [`DbPoolConfig::from_env`]
    /// (MAIR-565).
    ///
    /// # Errors
    ///
    /// Returns the last connection error once `timeout` has elapsed without a connection.
    pub async fn connect_with_retry(
        database_url: &str,
        timeout: Duration,
    ) -> Result<Self, DbError> {
        Self::connect_with_pool_config(database_url, timeout, DbPoolConfig::from_env()).await
    }

    /// [`Database::connect_with_retry`] with an explicit pool configuration instead of the
    /// environment's.
    ///
    /// # Errors
    ///
    /// Returns the last connection error once `timeout` has elapsed without a connection.
    pub async fn connect_with_pool_config(
        database_url: &str,
        timeout: Duration,
        pool_config: DbPoolConfig,
    ) -> Result<Self, DbError> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let attempt =
                tokio::time::timeout(remaining, pool_config.pool_options().connect(database_url))
                    .await;
            let error = match attempt {
                Ok(Ok(pool)) => {
                    return Ok(Self {
                        inner: Arc::new(DatabaseInner {
                            database_url: database_url.to_string(),
                            pool_config,
                            pool: pool_cell(pool),
                        }),
                    })
                }
                Ok(Err(e)) => DbError::from(e),
                Err(_) => DbError::Sqlx(sqlx::Error::PoolTimedOut),
            };
            if Instant::now() + CONNECT_RETRY_DELAY >= deadline {
                return Err(error);
            }
            tracing::warn!(error = %error, "Postgres unreachable, retrying");
            tokio::time::sleep(CONNECT_RETRY_DELAY).await;
        }
    }

    /// Runs `SELECT 1`: the cheapest round-trip proving Postgres accepts queries (readiness).
    ///
    /// # Errors
    ///
    /// Returns a [`DbError`] when no connection can be obtained or the query fails.
    pub async fn ping(&self) -> Result<(), DbError> {
        let pool = self.get_pool()?;
        sqlx::query("SELECT 1").execute(&pool).await?;
        Ok(())
    }

    /// Connections currently open in the pool, idle or in use (`0` without a pool). With
    /// `min_connections` set, never below it once the pool has warmed up, even after a pause.
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
    pub async fn pool_size(&self) -> u32 {
        self.inner.pool.get().map_or(0, PgPool::size)
    }

    /// The pool, read without any lock. Only when the URL could not even be parsed at startup is
    /// a lazy pool built here: no connection is attempted, so no request waits on another.
    fn get_pool(&self) -> Result<PgPool, DbError> {
        if let Some(pool) = self.inner.pool.get() {
            return Ok(pool.clone());
        }
        let pool = self
            .inner
            .pool_config
            .pool_options()
            .connect_lazy(&self.inner.database_url)
            .map_err(|_| DbError::Sqlx(sqlx::Error::PoolClosed))?;
        Ok(self.inner.pool.get_or_init(|| pool).clone())
    }

    /// Exécute une requête d'écriture (`INSERT`, `UPDATE`, `DELETE`) sans lire de résultat.
    ///
    /// # Errors
    ///
    /// Renvoie une [`DbError`] si la connexion au pool échoue, si un paramètre ne peut pas être
    /// lié ou si Postgres rejette la requête.
    pub async fn execute<Q: ApiRequestDto>(&self, query: &Q) -> Result<(), DbError> {
        let pool = self.get_pool()?;
        execute_on(&pool, query).await
    }

    /// L'API demande un seul résultat (équivalent à `fetch_one` de sqlx)
    ///
    /// # Errors
    ///
    /// Renvoie une [`DbError`] si la connexion au pool échoue, si un paramètre ne peut pas être
    /// lié ou si Postgres rejette la requête ; `DbError::NotFound` si aucune ligne
    /// n'est renvoyée et `DbError::MappingError` si le JSON ne correspond pas à `T`.
    pub async fn fetch_one<T, Q: ApiRequestDto>(&self, query: &Q) -> Result<T, DbError>
    where
        T: DeserializeOwned,
    {
        let pool = self.get_pool()?;
        fetch_one_on(&pool, query).await
    }

    /// Renvoie toutes les lignes, chacune décodée depuis une colonne JSON.
    ///
    /// # Errors
    ///
    /// Renvoie une [`DbError`] si la connexion au pool échoue, si un paramètre ne peut pas être
    /// lié ou si Postgres rejette la requête ; `DbError::MappingError` si une ligne ne
    /// correspond pas à `T`.
    pub async fn fetch_all<T, Q: ApiRequestDto>(&self, query: &Q) -> Result<Vec<T>, DbError>
    where
        T: DeserializeOwned,
    {
        let pool = self.get_pool()?;
        fetch_all_on(&pool, query).await
    }

    /// Renvoie une valeur scalaire unique décodée directement par sqlx.
    ///
    /// # Errors
    ///
    /// Renvoie une [`DbError`] si la connexion au pool échoue, si un paramètre ne peut pas être
    /// lié ou si Postgres rejette la requête ; `DbError::NotFound` si aucune ligne
    /// n'est renvoyée.
    pub async fn fetch_scalar<T, Q>(&self, query: &Q) -> Result<T, DbError>
    where
        Q: ApiRequestDto,
        T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres> + Send + Unpin,
    {
        let pool = self.get_pool()?;
        fetch_scalar_on(&pool, query).await
    }

    /// Starts a transaction: the queries run through the returned [`DbTransaction`] are applied
    /// all together on [`DbTransaction::commit`], or not at all.
    ///
    /// # Errors
    ///
    /// Returns a [`DbError`] if no connection can be obtained or `BEGIN` fails.
    pub async fn begin(&self) -> Result<DbTransaction, DbError> {
        let pool = self.get_pool()?;
        Ok(DbTransaction {
            tx: pool.begin().await?,
        })
    }
}

/// A Postgres transaction opened by [`Database::begin`].
///
/// Same query methods as [`Database`], all run on the transaction's connection. Dropping it
/// without calling [`Self::commit`] rolls it back (early return on `?` included).
pub struct DbTransaction {
    tx: sqlx::Transaction<'static, sqlx::Postgres>,
}

impl DbTransaction {
    /// # Errors
    ///
    /// Same as [`Database::execute`].
    pub async fn execute<Q: ApiRequestDto>(&mut self, query: &Q) -> Result<(), DbError> {
        execute_on(&mut *self.tx, query).await
    }

    /// # Errors
    ///
    /// Same as [`Database::fetch_one`].
    pub async fn fetch_one<T, Q: ApiRequestDto>(&mut self, query: &Q) -> Result<T, DbError>
    where
        T: DeserializeOwned,
    {
        fetch_one_on(&mut *self.tx, query).await
    }

    /// # Errors
    ///
    /// Same as [`Database::fetch_all`].
    pub async fn fetch_all<T, Q: ApiRequestDto>(&mut self, query: &Q) -> Result<Vec<T>, DbError>
    where
        T: DeserializeOwned,
    {
        fetch_all_on(&mut *self.tx, query).await
    }

    /// # Errors
    ///
    /// Same as [`Database::fetch_scalar`].
    pub async fn fetch_scalar<T, Q>(&mut self, query: &Q) -> Result<T, DbError>
    where
        Q: ApiRequestDto,
        T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres> + Send + Unpin,
    {
        fetch_scalar_on(&mut *self.tx, query).await
    }

    /// Applies every query of the transaction.
    ///
    /// # Errors
    ///
    /// Returns a [`DbError`] if `COMMIT` fails (e.g. a deferred constraint); nothing is applied.
    pub async fn commit(self) -> Result<(), DbError> {
        self.tx.commit().await.map_err(DbError::from)
    }

    /// Discards every query of the transaction (same as dropping it, but awaited).
    ///
    /// # Errors
    ///
    /// Returns a [`DbError`] if `ROLLBACK` fails.
    pub async fn rollback(self) -> Result<(), DbError> {
        self.tx.rollback().await.map_err(DbError::from)
    }
}

// --- Queries on any executor: the pool, or the connection of a transaction ---

async fn execute_on<'e, E, Q>(executor: E, query: &Q) -> Result<(), DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    Q: ApiRequestDto,
{
    let args = build_arguments(query.query_params())?;
    sqlx::query_with(sqlx::AssertSqlSafe(query.query_sql()), args)
        .execute(executor)
        .await?;
    Ok(())
}

async fn fetch_one_on<'e, E, T, Q>(executor: E, query: &Q) -> Result<T, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    T: DeserializeOwned,
    Q: ApiRequestDto,
{
    let args = build_arguments(query.query_params())?;
    let json_val: serde_json::Value =
        sqlx::query_scalar_with(sqlx::AssertSqlSafe(query.query_sql()), args)
            .fetch_one(executor)
            .await?;
    // Serde transforme le JSON directement dans le DTO de l'API
    serde_json::from_value(json_val)
        .map_err(|e| DbError::MappingError(crate::error::describe_json_error(&e)))
}

async fn fetch_all_on<'e, E, T, Q>(executor: E, query: &Q) -> Result<Vec<T>, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    T: DeserializeOwned,
    Q: ApiRequestDto,
{
    let args = build_arguments(query.query_params())?;
    // Récupère une liste de valeurs JSON (une par ligne)
    let json_values: Vec<serde_json::Value> =
        sqlx::query_scalar_with(sqlx::AssertSqlSafe(query.query_sql()), args)
            .fetch_all(executor)
            .await?;
    json_values
        .into_iter()
        .map(|json_val| {
            serde_json::from_value(json_val)
                .map_err(|e| DbError::MappingError(crate::error::describe_json_error(&e)))
        })
        .collect()
}

async fn fetch_scalar_on<'e, E, T, Q>(executor: E, query: &Q) -> Result<T, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    Q: ApiRequestDto,
    T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres> + Send + Unpin,
{
    let args = build_arguments(query.query_params())?;
    let result = sqlx::query_scalar_with(sqlx::AssertSqlSafe(query.query_sql()), args)
        .fetch_one(executor)
        .await?;
    Ok(result)
}
