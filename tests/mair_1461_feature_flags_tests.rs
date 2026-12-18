//! Feature flags read at startup (MAIR-1461): parsing of `FEATURE_FLAGS` and the `404` gate.

use actix_web::{
    http::{header::CONTENT_TYPE, StatusCode},
    test as actix_test, web, App, HttpResponse,
};
use mairie360_api_lib::features::{feature_gate, FeatureFlags, FeatureGate, FEATURE_FLAGS_ENV};
use serial_test::serial;
use std::io::Write;
use std::sync::{Arc, Mutex};

/// Log lines written through `tracing` while the returned guard lives (this thread only).
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn capture() -> (Self, tracing::subscriber::DefaultGuard) {
        let logs = Self::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        (logs, tracing::subscriber::set_default(subscriber))
    }

    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

// --- Parsing -------------------------------------------------------------------------------

#[test]
fn a_list_enables_its_flags_only() {
    let flags = FeatureFlags::parse("reports, project-budget");
    assert!(flags.is_enabled("reports"));
    assert!(flags.is_enabled("project-budget"));
    assert!(!flags.is_enabled("messaging-reactions"));
    assert!(!flags.enables_all());
    assert_eq!(flags.enabled_names(), vec!["project-budget", "reports"]);
    assert_eq!(flags.to_string(), "project-budget, reports");
}

#[test]
fn entries_are_trimmed_and_empty_entries_ignored() {
    let flags = FeatureFlags::parse(" ,reports ,, \t project-budget\t,");
    assert_eq!(flags.enabled_names(), vec!["project-budget", "reports"]);
}

#[test]
fn a_star_alone_enables_every_flag() {
    for value in ["*", " * ", "\t*\n"] {
        let flags = FeatureFlags::parse(value);
        assert!(flags.enables_all(), "{value:?}");
        assert!(flags.is_enabled("anything-at-all"));
        assert_eq!(flags.enabled_names(), Vec::<&str>::new());
        assert_eq!(flags.to_string(), "all");
    }
    assert_eq!(FeatureFlags::parse("*"), FeatureFlags::all());
}

#[test]
fn an_empty_value_disables_every_flag() {
    for value in ["", "   ", ",", " , ,"] {
        let flags = FeatureFlags::parse(value);
        assert!(!flags.enables_all(), "{value:?}");
        assert!(!flags.is_enabled("reports"));
        assert_eq!(flags.to_string(), "none");
    }
    assert_eq!(FeatureFlags::default(), FeatureFlags::none());
}

#[test]
fn invalid_entries_are_ignored_and_the_others_kept() {
    let flags = FeatureFlags::parse("Reports,mair-1461,project_budget,*,reports,a b,ok-flag");
    assert_eq!(flags.enabled_names(), vec!["ok-flag", "reports"]);
    // A `*` among other entries is not "every flag".
    assert!(!flags.enables_all());
    assert!(!flags.is_enabled("mair-1461"));
    assert!(!flags.is_enabled("Reports"));
}

#[test]
fn an_invalid_entry_is_logged_by_position_and_length_only() {
    let (logs, _guard) = Logs::capture();
    let flags = FeatureFlags::parse("reports, Secret_Value ,mair-1461");
    assert_eq!(flags.enabled_names(), vec!["reports"]);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(text.contains("invalid feature flag name ignored"), "{text}");
    assert!(text.contains("variable=\"FEATURE_FLAGS\""), "{text}");
    assert!(text.contains("position=1 length=12"), "{text}");
    assert!(text.contains("position=2 length=9"), "{text}");
    assert!(!text.contains("Secret_Value"), "{text}");
    assert!(!text.contains("mair-1461"), "{text}");
}

#[test]
fn a_valid_list_logs_nothing() {
    let (logs, _guard) = Logs::capture();
    let _ = FeatureFlags::parse("reports, project-budget");
    let _ = FeatureFlags::parse("*");
    assert_eq!(logs.text(), "");
}

#[test]
fn a_gate_knows_its_flag() {
    let gate = feature_gate("monthly-reports");
    assert_eq!(gate.name(), "monthly-reports");
    assert_eq!(FeatureGate::new("reports").name(), "reports");
    assert!(format!("{gate:?}").contains("monthly-reports"));
}

// --- Environment ---------------------------------------------------------------------------

#[test]
#[serial(feature_flags_env)]
fn an_unset_variable_disables_every_flag() {
    temp_env::with_var_unset(FEATURE_FLAGS_ENV, || {
        let flags = FeatureFlags::from_env();
        assert_eq!(flags, FeatureFlags::none());
        assert!(!flags.is_enabled("reports"));
    });
}

#[test]
#[serial(feature_flags_env)]
fn the_variable_is_read_by_from_env() {
    temp_env::with_var(FEATURE_FLAGS_ENV, Some("*"), || {
        assert!(FeatureFlags::from_env().enables_all());
    });
    temp_env::with_var(FEATURE_FLAGS_ENV, Some("reports"), || {
        let flags = FeatureFlags::from_env();
        assert!(flags.is_enabled("reports"));
        assert!(!flags.is_enabled("project-budget"));
    });
    temp_env::with_var(FEATURE_FLAGS_ENV, Some(""), || {
        assert_eq!(FeatureFlags::from_env(), FeatureFlags::none());
    });
}

// --- Gate ----------------------------------------------------------------------------------

async fn feature() -> HttpResponse {
    HttpResponse::Ok().body("feature")
}

async fn unflagged() -> HttpResponse {
    HttpResponse::Ok().body("unflagged")
}

/// An app with a gated scope, a gated resource and an unflagged route.
macro_rules! app {
    ($($app_data:expr)?) => {
        actix_test::init_service(
            App::new()
                $(.app_data($app_data))?
                .service(
                    web::scope("/reports")
                        .wrap(feature_gate("reports"))
                        .route("/monthly", web::get().to(feature)),
                )
                .service(
                    web::resource("/budget")
                        .wrap(feature_gate("project-budget"))
                        .route(web::get().to(feature)),
                )
                .route("/plain", web::get().to(unflagged)),
        )
        .await
    };
}

/// `(status, content type, body)` of a `GET` on the app.
macro_rules! status_and_body {
    ($app:expr, $uri:expr) => {{
        let res =
            actix_test::call_service($app, actix_test::TestRequest::get().uri($uri).to_request())
                .await;
        let status = res.status();
        let content_type = res
            .headers()
            .get(CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_owned());
        let body = actix_test::read_body(res).await;
        (
            status,
            content_type,
            String::from_utf8(body.to_vec()).unwrap(),
        )
    }};
}

/// What actix answers for a path no route matches: `404`, no content type, no body.
fn assert_disabled(answer: &(StatusCode, Option<String>, String)) {
    assert_eq!(answer, &(StatusCode::NOT_FOUND, None, String::new()));
}

#[actix_web::test]
async fn an_enabled_feature_answers() {
    let app = app!(web::Data::new(FeatureFlags::parse(
        "reports,project-budget"
    )));
    let (status, _, body) = status_and_body!(&app, "/reports/monthly");
    assert_eq!((status, body.as_str()), (StatusCode::OK, "feature"));
    let (status, _, body) = status_and_body!(&app, "/budget");
    assert_eq!((status, body.as_str()), (StatusCode::OK, "feature"));
}

#[actix_web::test]
async fn a_disabled_feature_answers_like_an_unknown_path() {
    let app = app!(web::Data::new(FeatureFlags::parse("project-budget")));
    let hidden = status_and_body!(&app, "/reports/monthly");
    assert_disabled(&hidden);
    assert_eq!(hidden, status_and_body!(&app, "/no-such-route"));
    let (status, _, body) = status_and_body!(&app, "/budget");
    assert_eq!((status, body.as_str()), (StatusCode::OK, "feature"));
}

#[actix_web::test]
async fn every_feature_answers_with_a_star_and_none_without_configuration() {
    let app = app!(web::Data::new(FeatureFlags::parse("*")));
    assert_eq!(status_and_body!(&app, "/reports/monthly").0, StatusCode::OK);
    assert_eq!(status_and_body!(&app, "/budget").0, StatusCode::OK);

    let app = app!(web::Data::new(FeatureFlags::none()));
    assert_disabled(&status_and_body!(&app, "/reports/monthly"));
    assert_disabled(&status_and_body!(&app, "/budget"));
}

#[actix_web::test]
#[serial(feature_flags_env)]
async fn an_unset_variable_disables_the_gated_routes() {
    let flags = temp_env::with_var_unset(FEATURE_FLAGS_ENV, FeatureFlags::from_env);
    let app = app!(web::Data::new(flags));
    assert_disabled(&status_and_body!(&app, "/reports/monthly"));
    assert_disabled(&status_and_body!(&app, "/budget"));
}

#[actix_web::test]
async fn a_route_without_a_flag_is_unchanged() {
    for flags in [FeatureFlags::none(), FeatureFlags::all()] {
        let app = app!(web::Data::new(flags));
        let (status, content_type, body) = status_and_body!(&app, "/plain");
        assert_eq!((status, body.as_str()), (StatusCode::OK, "unflagged"));
        assert_eq!(content_type, None);
    }
    // Without any flag configuration either.
    let app = app!();
    assert_eq!(status_and_body!(&app, "/plain").0, StatusCode::OK);
}

#[actix_web::test]
async fn without_feature_flags_in_app_data_the_feature_is_disabled() {
    let (logs, _guard) = Logs::capture();
    let app = app!();
    assert_disabled(&status_and_body!(&app, "/reports/monthly"));
    assert_disabled(&status_and_body!(&app, "/budget"));
    // The wiring mistake is logged, with the flag it hid.
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains("feature_gate without FeatureFlags in app data"),
        "{text}"
    );
    assert!(text.contains("flag=\"reports\""), "{text}");
    assert!(text.contains("flag=\"project-budget\""), "{text}");
}

#[actix_web::test]
async fn a_plain_feature_flags_app_data_is_read_too() {
    let app = app!(FeatureFlags::parse("reports"));
    assert_eq!(status_and_body!(&app, "/reports/monthly").0, StatusCode::OK);
    assert_disabled(&status_and_body!(&app, "/budget"));
}

#[actix_web::test]
async fn the_gate_answers_before_the_handler_runs() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    async fn counted() -> HttpResponse {
        CALLS.fetch_add(1, Ordering::SeqCst);
        HttpResponse::Ok().finish()
    }
    let app = actix_test::init_service(
        App::new()
            .app_data(web::Data::new(FeatureFlags::none()))
            .service(
                web::scope("/reports")
                    .wrap(feature_gate("reports"))
                    .route("/", web::post().to(counted)),
            ),
    )
    .await;
    let res = actix_test::call_service(
        &app,
        actix_test::TestRequest::post()
            .uri("/reports/")
            .to_request(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(CALLS.load(Ordering::SeqCst), 0);
}

#[test]
#[should_panic(expected = "invalid feature flag name")]
fn a_gate_on_an_invalid_name_is_refused() {
    let _ = feature_gate("MAIR-1461");
}

#[test]
#[should_panic(expected = "invalid feature flag name")]
fn a_gate_named_after_a_ticket_is_refused() {
    let _ = feature_gate("mair-1461");
}

/// Status of a request with `method` on `uri`.
macro_rules! status_of {
    ($app:expr, $method:expr, $uri:expr) => {{
        let request = actix_test::TestRequest::default()
            .method($method)
            .uri($uri)
            .to_request();
        actix_test::call_service($app, request).await.status()
    }};
}

#[actix_web::test]
async fn a_wrong_method_on_a_disabled_feature_answers_like_an_unknown_path() {
    use actix_web::http::Method;
    // The supported registrations: method routes in a gated scope, and a gated resource holding
    // method routes. The gate wraps the resource's own `405` fallback, so a wrong method answers
    // like a path the app does not serve.
    let hidden = actix_test::init_service(
        App::new()
            .app_data(web::Data::new(FeatureFlags::none()))
            .service(
                web::scope("/reports")
                    .wrap(feature_gate("reports"))
                    .route("/monthly", web::get().to(feature)),
            )
            .service(
                web::resource("/budget")
                    .wrap(feature_gate("project-budget"))
                    .route(web::get().to(feature)),
            ),
    )
    .await;
    let absent = actix_test::init_service(App::new()).await;
    for uri in ["/reports/monthly", "/budget"] {
        for method in [Method::GET, Method::POST, Method::DELETE] {
            assert_eq!(
                status_of!(&hidden, method.clone(), uri),
                status_of!(&absent, method.clone(), uri),
                "{method} {uri}"
            );
        }
    }
}

#[actix_web::test]
async fn a_method_guard_on_the_gated_resource_itself_is_seen_before_the_gate() {
    use actix_web::{guard, http::Method};
    // Documented limit of `feature_gate`: actix checks a guard of the resource before calling
    // its middlewares, so a refused method answers 405 whatever the flag. Put the method on
    // the routes (`.route(web::get().to(..))`), never as a guard of a gated resource.
    let hidden = actix_test::init_service(
        App::new()
            .app_data(web::Data::new(FeatureFlags::none()))
            .service(
                web::resource("/milestones")
                    .guard(guard::Get())
                    .wrap(feature_gate("milestones"))
                    .to(feature),
            ),
    )
    .await;
    assert_eq!(
        status_of!(&hidden, Method::GET, "/milestones"),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        status_of!(&hidden, Method::POST, "/milestones"),
        StatusCode::METHOD_NOT_ALLOWED
    );
}
