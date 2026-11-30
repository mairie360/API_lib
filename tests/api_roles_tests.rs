//! The tests connect as each API's login role, not as the superuser (MAIR-556).
//!
//! A superuser ignores the `GRANT`s of `repeatable/security/api_grants.sql` (Database), so a
//! query an API's role may not run used to pass in CI and fail in staging with
//! `permission denied`. These tests check that the roles get a password from the test setup,
//! that the queries this crate runs on every request of every API are granted to every role,
//! and that a query outside a role's scope is refused.

use mairie360_api_lib::database::db_interface::Database;
use mairie360_api_lib::database::query_views::{
    HasAccessQueryView, IsAdminQueryView, IsUserActiveByIdQueryView,
};
use mairie360_api_lib::test_setup::db_setup::{API_ROLES, ROLES_WITHOUT_ACCESS_GUARD};
use mairie360_api_lib::test_setup::http_setup::{test_app_state_as, SeededUser};
use mairie360_api_lib::test_setup::queries_setup::{get_shared_db, get_shared_db_as};
use serial_test::serial;
use sqlx::error::DatabaseError;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

/// SQLSTATE of `permission denied`.
const INSUFFICIENT_PRIVILEGE: &str = "42501";

async fn raw_pool(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(3))
        .connect(url)
        .await
        .expect("Failed to connect to the test database")
}

#[tokio::test]
#[serial]
async fn every_api_role_connects_as_itself_without_superuser_rights() {
    for role in API_ROLES {
        let pool = raw_pool(&get_shared_db_as(role).await).await;
        let (user, is_superuser): (String, bool) = sqlx::query_as(
            "SELECT current_user::TEXT, rolsuper FROM pg_roles WHERE rolname = current_user",
        )
        .fetch_one(&pool)
        .await
        .unwrap_or_else(|e| panic!("{role} cannot connect: {e}"));

        assert_eq!(user, role);
        assert!(!is_superuser, "{role} must not be a superuser");
    }
}

#[tokio::test]
#[serial]
async fn the_shared_db_stays_superuser_for_the_fixtures() {
    let (_container, url) = get_shared_db().await;
    let pool = raw_pool(url).await;
    let is_superuser: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
            .fetch_one(&pool)
            .await
            .unwrap();

    assert!(is_superuser);
}

/// The middlewares of this crate run these views for every API: the JWT check
/// (`is_user_active_by_id`), the admin
/// guard (`is_admin`) and the access guard (`check_access`).
#[tokio::test]
#[serial]
async fn every_api_role_runs_the_middleware_queries() {
    let alice = SeededUser::Alice.id().await;

    for role in API_ROLES {
        let db = Database::new(&get_shared_db_as(role).await).await;

        let active: bool = db
            .fetch_scalar(&IsUserActiveByIdQueryView::new(alice))
            .await
            .unwrap_or_else(|e| panic!("{role}: is_user_active_by_id failed: {e}"));
        assert!(active, "{role}: Alice is active");

        let _: bool = db
            .fetch_scalar(&IsAdminQueryView::new(alice))
            .await
            .unwrap_or_else(|e| panic!("{role}: is_admin failed: {e}"));

        let access = db
            .fetch_scalar::<i32, _>(&HasAccessQueryView::new(alice, "document", "read", Some(1)))
            .await;
        if ROLES_WITHOUT_ACCESS_GUARD.contains(&role) {
            assert!(access.is_err(), "{role} must not be granted check_access");
            // The lib error hides the SQLSTATE: ask again on a plain connection, so a lost
            // connection cannot pass for a refusal.
            let error = sqlx::query("SELECT check_access($1, 'document', 'read', 1)")
                .bind(i32::try_from(alice).expect("seeded id fits in an INT"))
                .fetch_optional(&raw_pool(&get_shared_db_as(role).await).await)
                .await
                .expect_err("check_access must be refused");
            let code = error
                .as_database_error()
                .and_then(sqlx::error::DatabaseError::code);
            assert_eq!(code.as_deref(), Some(INSUFFICIENT_PRIVILEGE), "{role}");
        } else {
            access.unwrap_or_else(|e| panic!("{role}: check_access failed: {e}"));
        }
    }
}

/// The business API and the authentication API each connect with a role of their own.
/// The business role reads what its modules serve; the authentication role reads the credentials
/// a sign-in checks and no business table, and the business tables stay closed to it.
#[tokio::test]
#[serial]
async fn mair_1239_the_business_and_authentication_roles_keep_to_their_perimeter() {
    let business = raw_pool(&get_shared_db_as("mairie360_api").await).await;
    for sql in [
        "SELECT title FROM projects LIMIT 1",
        "SELECT name FROM events LIMIT 1",
        "SELECT content FROM messages LIMIT 1",
        "SELECT title FROM courses LIMIT 1",
    ] {
        sqlx::query(sql)
            .fetch_optional(&business)
            .await
            .unwrap_or_else(|e| panic!("mairie360_api: {sql}: {e}"));
    }
    for sql in [
        "DELETE FROM users WHERE id = -1",
        "SELECT * FROM users_audit_log LIMIT 1",
    ] {
        let error = sqlx::query(sql)
            .fetch_optional(&business)
            .await
            .expect_err("mairie360_api must not run this query");
        let code = error.as_database_error().and_then(DatabaseError::code);
        assert_eq!(code.as_deref(), Some(INSUFFICIENT_PRIVILEGE), "{sql}");
    }

    let authentication = raw_pool(&get_shared_db_as("auth_api").await).await;
    for sql in [
        "SELECT id, password, first_connect FROM users LIMIT 1",
        "SELECT id FROM sessions LIMIT 1",
    ] {
        sqlx::query(sql)
            .fetch_optional(&authentication)
            .await
            .unwrap_or_else(|e| panic!("auth_api: {sql}: {e}"));
    }
    for sql in [
        "SELECT title FROM projects LIMIT 1",
        "SELECT name FROM events LIMIT 1",
        "SELECT content FROM messages LIMIT 1",
        "SELECT title FROM courses LIMIT 1",
        "SELECT name FROM groups LIMIT 1",
        "UPDATE users SET is_archived = TRUE WHERE id = -1",
        "DELETE FROM sessions WHERE user_id = -1",
    ] {
        let error = sqlx::query(sql)
            .fetch_optional(&authentication)
            .await
            .expect_err("auth_api must not run this query");
        let code = error.as_database_error().and_then(DatabaseError::code);
        assert_eq!(code.as_deref(), Some(INSUFFICIENT_PRIVILEGE), "{sql}");
    }
}

#[tokio::test]
#[serial]
async fn a_query_outside_the_role_scope_is_refused() {
    // project_api reads the users' names, never their password hashes nor their sessions.
    let pool = raw_pool(&get_shared_db_as("project_api").await).await;

    for sql in [
        "SELECT password FROM users LIMIT 1",
        "SELECT token_hash FROM sessions LIMIT 1",
    ] {
        let error = sqlx::query(sql)
            .fetch_optional(&pool)
            .await
            .expect_err("project_api must not run this query");
        let code = error.as_database_error().and_then(DatabaseError::code);

        assert_eq!(code.as_deref(), Some(INSUFFICIENT_PRIVILEGE), "{sql}");
    }

    // The same query passes as the superuser, which is why the APIs must not test with it.
    let (_container, url) = get_shared_db().await;
    let superuser = raw_pool(url).await;
    sqlx::query("SELECT password FROM users LIMIT 1")
        .fetch_optional(&superuser)
        .await
        .expect("the superuser ignores the grants");
}

#[tokio::test]
#[serial]
async fn the_app_state_of_an_api_role_is_ready() {
    let state = test_app_state_as("compliance_api").await;

    assert!(state.readiness().await.postgres);
}

#[tokio::test]
#[should_panic(expected = "is not an API role")]
async fn an_unknown_role_is_refused() {
    get_shared_db_as("postgres").await;
}
