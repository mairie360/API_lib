use super::DbFailure;
use crate::database::error::DbError;
use crate::error::ApiLibError;

/// SQLSTATE classes answered as a client error: invalid input value (`22xxx`, e.g. a value too
/// long for its column) and integrity constraint (`23xxx`, e.g. a `CHECK`).
const CLIENT_SQLSTATE_CLASSES: [&str; 2] = ["22", "23"];

/// Sorts `error` into a [`DbFailure`].
#[must_use]
pub fn classify_db_failure(error: &ApiLibError) -> DbFailure {
    let ApiLibError::Database(error) = error else {
        return DbFailure::Internal;
    };
    match error {
        DbError::UniqueViolation(_) => DbFailure::Conflict,
        DbError::NotFound
        | DbError::ForeignKeyViolation(_)
        | DbError::Sqlx(sqlx::Error::RowNotFound) => DbFailure::NotFound,
        DbError::Sqlx(sqlx::Error::PoolClosed | sqlx::Error::PoolTimedOut | sqlx::Error::Io(_)) => {
            DbFailure::Unavailable
        }
        DbError::Sqlx(sqlx::Error::Database(db_error)) => match db_error.code() {
            Some(code) if CLIENT_SQLSTATE_CLASSES.iter().any(|c| code.starts_with(c)) => {
                DbFailure::Invalid
            }
            _ => DbFailure::Internal,
        },
        DbError::Internal(_) | DbError::MappingError(_) | DbError::Sqlx(_) => DbFailure::Internal,
    }
}

#[cfg(test)]
mod tests {
    use super::{classify_db_failure, DbFailure};
    use crate::database::error::DbError;
    use crate::error::ApiLibError;

    fn db(error: DbError) -> ApiLibError {
        ApiLibError::Database(error)
    }

    #[test]
    fn constraint_violations_are_client_errors() {
        assert_eq!(
            classify_db_failure(&db(DbError::UniqueViolation("users_email_key".into()))),
            DbFailure::Conflict
        );
        assert_eq!(
            classify_db_failure(&db(DbError::ForeignKeyViolation("fk".into()))),
            DbFailure::NotFound
        );
        assert_eq!(
            classify_db_failure(&db(DbError::NotFound)),
            DbFailure::NotFound
        );
        assert_eq!(
            classify_db_failure(&db(DbError::Sqlx(sqlx::Error::RowNotFound))),
            DbFailure::NotFound
        );
    }

    #[test]
    fn unreachable_database_is_unavailable() {
        assert_eq!(
            classify_db_failure(&db(DbError::Sqlx(sqlx::Error::PoolTimedOut))),
            DbFailure::Unavailable
        );
        assert_eq!(
            classify_db_failure(&db(DbError::Sqlx(sqlx::Error::PoolClosed))),
            DbFailure::Unavailable
        );
    }

    #[test]
    fn everything_else_is_internal() {
        assert_eq!(
            classify_db_failure(&db(DbError::MappingError("bad json".into()))),
            DbFailure::Internal
        );
        assert_eq!(
            classify_db_failure(&db(DbError::Internal("bind".into()))),
            DbFailure::Internal
        );
        assert_eq!(
            classify_db_failure(&db(DbError::Sqlx(sqlx::Error::Protocol("x".into())))),
            DbFailure::Internal
        );
        let serialization =
            ApiLibError::Serialization(serde_json::from_str::<u8>("x").expect_err("invalid JSON"));
        assert_eq!(classify_db_failure(&serialization), DbFailure::Internal);
    }
}
