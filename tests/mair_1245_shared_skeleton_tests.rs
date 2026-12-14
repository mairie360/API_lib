//! MAIR-1245: the skeleton the APIs used to copy (headers, client address, password hashing off
//! the workers, INT8 ids, readiness ping, failure classification) is served by the lib.

use actix_web::http::header::{CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use actix_web::{test as actix_test, web, App, HttpRequest, HttpResponse};
use mairie360_api_lib::database::db_failure::{log_db_failure, DbFailure};
use mairie360_api_lib::database::db_interface::{id_from_sql_i64, id_to_sql_i64, ApiRequestDto};
use mairie360_api_lib::database::error::DbError;
use mairie360_api_lib::database::query_views::PingQueryView;
use mairie360_api_lib::error::ApiLibError;
use mairie360_api_lib::headers::default_headers;
use mairie360_api_lib::password::{hash_password_async, is_hashed, verify_password_async};
use mairie360_api_lib::security::{client_ip, parse_trusted_proxies, resolve_client_ip};
use mairie360_api_lib::validation::{check_length, check_no_control};

#[actix_web::test]
async fn default_headers_complete_plain_text_answers_only() {
    let app = actix_test::init_service(App::new().wrap(default_headers()).route(
        "/",
        web::get().to(|| async { HttpResponse::NotFound().body("nope") }),
    ))
    .await;
    let resp =
        actix_test::call_service(&app, actix_test::TestRequest::get().uri("/").to_request()).await;
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "text/plain; charset=utf-8"
    );
    assert_eq!(
        resp.headers().get(X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
}

#[actix_web::test]
async fn client_ip_reads_the_forwarded_chain_of_a_trusted_peer_only() {
    async fn echo(req: HttpRequest) -> HttpResponse {
        HttpResponse::Ok().body(client_ip(&req).to_string())
    }
    let app = actix_test::init_service(App::new().route("/", web::get().to(echo))).await;

    // The default trusted ranges include the private ranges: an in-cluster ingress.
    let behind_ingress = actix_test::TestRequest::get()
        .uri("/")
        .peer_addr("10.42.0.7:5000".parse().unwrap())
        .insert_header(("X-Forwarded-For", "1.2.3.4, 198.51.100.9"))
        .to_request();
    let body = actix_test::read_body(actix_test::call_service(&app, behind_ingress).await).await;
    assert_eq!(body, "198.51.100.9");

    let direct = actix_test::TestRequest::get()
        .uri("/")
        .peer_addr("203.0.113.7:5000".parse().unwrap())
        .insert_header(("X-Forwarded-For", "1.2.3.4"))
        .to_request();
    let body = actix_test::read_body(actix_test::call_service(&app, direct).await).await;
    assert_eq!(body, "203.0.113.7");
}

#[test]
fn resolve_client_ip_without_peer_is_unspecified() {
    let trusted = parse_trusted_proxies("10.0.0.0/8");
    assert_eq!(
        resolve_client_ip(None, &[], &trusted).to_string(),
        "0.0.0.0"
    );
}

#[actix_web::test]
async fn password_hash_and_verify_run_off_the_worker() {
    let hash = hash_password_async("correct horse battery staple")
        .await
        .unwrap();
    assert!(is_hashed(&hash));
    assert!(verify_password_async("correct horse battery staple", &hash)
        .await
        .unwrap());
    assert!(!verify_password_async("wrong", &hash).await.unwrap());
    assert!(verify_password_async("x", "not a phc string")
        .await
        .is_err());
}

#[test]
fn int8_ids_saturate_instead_of_wrapping() {
    assert_eq!(id_to_sql_i64(42), 42);
    assert_eq!(id_to_sql_i64(u64::MAX), i64::MAX);
    assert_eq!(id_from_sql_i64(-1), 0);
    assert_eq!(id_from_sql_i64(7), 7);
}

#[test]
fn ping_is_select_one() {
    assert_eq!(PingQueryView.query_sql(), "SELECT 1");
}

#[test]
fn log_db_failure_returns_the_classification() {
    let error = ApiLibError::Database(DbError::UniqueViolation("users_email_key".into()));
    assert_eq!(log_db_failure("test", &error), DbFailure::Conflict);
}

#[test]
fn length_and_control_checks_are_public() {
    assert!(check_length("name", "abc", 3).is_ok());
    assert_eq!(
        check_length("name", "abcd", 3).unwrap_err().to_string(),
        "Invalid `name`: must be at most 3 characters"
    );
    assert_eq!(
        check_no_control("name", "a\u{0}b").unwrap_err().to_string(),
        "Invalid `name`: must not contain control characters"
    );
}
