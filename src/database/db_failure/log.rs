use super::{classify_db_failure, DbFailure};
use crate::error::ApiLibError;

/// Logs `error` with `context` (what the handler was doing) and returns its [`DbFailure`].
///
/// Server-side failures are logged at `ERROR`, the ones caused by the request at `WARN`. The
/// message stays in the logs: callers answer with their own generic body, never with the
/// Postgres message (it names tables, columns and constraints).
pub fn log_db_failure(context: &str, error: &ApiLibError) -> DbFailure {
    let failure = classify_db_failure(error);
    match failure {
        DbFailure::Internal | DbFailure::Unavailable => {
            tracing::error!(context, ?failure, error = %error, "database error");
        }
        DbFailure::Conflict | DbFailure::NotFound | DbFailure::Invalid => {
            tracing::warn!(context, ?failure, error = %error, "database error");
        }
    }
    failure
}
