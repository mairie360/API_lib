//! Shared request validation (MAIR-426): free text keeps `<`, `>` and `&`.

use actix_web::{http::StatusCode, test as actix_test, web, App, HttpResponse, ResponseError};
use mairie360_api_lib::validation::{
    check_description, check_label, check_opaque, check_optional, Validate, ValidatedJson,
    ValidatedQuery, ValidationError,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Body {
    name: String,
}

impl Validate for Body {
    fn validate(&self) -> Result<(), ValidationError> {
        check_label("name", &self.name, 8)
    }
}

async fn echo_json(body: ValidatedJson<Body>) -> HttpResponse {
    HttpResponse::Ok().body(body.into_inner().name)
}

async fn echo_query(query: ValidatedQuery<Body>) -> HttpResponse {
    HttpResponse::Ok().body(query.into_inner().name)
}

async fn call(request: actix_test::TestRequest) -> (StatusCode, String) {
    let app = actix_test::init_service(
        App::new()
            .route("/json", web::post().to(echo_json))
            .route("/query", web::get().to(echo_query)),
    )
    .await;
    let response = actix_test::call_service(&app, request.to_request()).await;
    let status = response.status();
    let body = actix_test::read_body(response).await;
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[actix_web::test]
async fn validated_json_passes_a_valid_body_through() {
    let request = actix_test::TestRequest::post()
        .uri("/json")
        .set_json(serde_json::json!({ "name": "a > b" }));
    assert_eq!(call(request).await, (StatusCode::OK, "a > b".to_owned()));
}

#[actix_web::test]
async fn validated_json_answers_400_naming_the_field() {
    let request = actix_test::TestRequest::post()
        .uri("/json")
        .set_json(serde_json::json!({ "name": "much too long" }));
    assert_eq!(
        call(request).await,
        (
            StatusCode::BAD_REQUEST,
            "Invalid `name`: must be at most 8 characters".to_owned()
        )
    );
}

#[actix_web::test]
async fn validated_json_answers_400_on_a_malformed_body() {
    let request = actix_test::TestRequest::post()
        .uri("/json")
        .insert_header(("content-type", "application/json"))
        .set_payload("{");
    assert_eq!(call(request).await.0, StatusCode::BAD_REQUEST);
}

#[actix_web::test]
async fn validated_json_answers_400_when_the_body_is_not_json() {
    // actix-web 4.22 answers 415 here; the APIs document 400.
    for request in [
        actix_test::TestRequest::post().uri("/json"),
        actix_test::TestRequest::post()
            .uri("/json")
            .insert_header(("content-type", "text/plain"))
            .set_payload("name"),
    ] {
        assert_eq!(call(request).await.0, StatusCode::BAD_REQUEST);
    }
}

#[actix_web::test]
async fn validated_query_passes_a_valid_query_through() {
    let request = actix_test::TestRequest::get().uri("/query?name=a%3Cb");
    assert_eq!(call(request).await, (StatusCode::OK, "a<b".to_owned()));
}

#[actix_web::test]
async fn validated_query_answers_400_on_invalid_or_missing_values() {
    let (status, body) = call(actix_test::TestRequest::get().uri("/query?name=%20")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, "Invalid `name`: must not be empty");
    assert_eq!(
        call(actix_test::TestRequest::get().uri("/query")).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[test]
fn free_text_keeps_angle_brackets_and_ampersands() {
    assert!(check_label("name", "Voirie <-> Urbanisme & Co", 64).is_ok());
    assert!(check_description("description", "budget > 10 000 € <3", 1000).is_ok());
    assert!(check_description("message", "<script>alert(1)</script>", 1000).is_ok());
}

#[test]
fn label_rejects_blank_long_and_control() {
    assert!(check_label("name", "Service urbanisme", 64).is_ok());
    assert!(check_label("name", "  ", 64).is_err());
    assert!(check_label("name", &"a".repeat(65), 64).is_err());
    assert!(check_label("name", "Service\0", 64).is_err());
}

#[test]
fn label_counts_characters_not_bytes() {
    assert!(check_label("name", &"é".repeat(64), 64).is_ok());
}

#[test]
fn description_allows_line_breaks_only() {
    assert!(check_description("description", "a\nb\r\n\tc", 1000).is_ok());
    assert!(check_description("description", "", 1000).is_ok());
    assert!(check_description("description", "a\0b", 1000).is_err());
    assert!(check_description("description", &"a".repeat(1001), 1000).is_err());
}

#[test]
fn opaque_rejects_nul() {
    assert!(check_opaque("token", "Zm9vYmFy", 512).is_ok());
    assert!(check_opaque("token", "abc\0", 512).is_err());
}

#[test]
fn optional_skips_absent_values() {
    assert!(check_optional(None, |v| check_label("name", v, 64)).is_ok());
    assert!(check_optional(Some(" "), |v| check_label("name", v, 64)).is_err());
}

#[test]
fn a_validation_error_is_a_400() {
    let error = ValidationError::new("title", "must not be empty");
    assert_eq!(error.status_code(), StatusCode::BAD_REQUEST);
    assert_eq!(error.to_string(), "Invalid `title`: must not be empty");
}

// MAIR-1438: invisible, format and bidirectional characters are not a name.
#[test]
fn label_rejects_invisible_and_bidi_only() {
    for c in [
        '\u{200B}', '\u{FEFF}', '\u{2060}', '\u{3164}', '\u{202E}', '\u{202A}', '\u{2066}',
        '\u{2069}', '\u{00AD}', '\u{200D}',
    ] {
        let alone = c.to_string();
        assert!(check_label("name", &alone, 64).is_err(), "{c:?} alone");
        let mixed = format!(" {c} {c}");
        assert!(
            check_label("name", &mixed, 64).is_err(),
            "{c:?} mixed with spaces"
        );
    }
}

#[test]
fn label_rejects_a_bidi_control_inside_a_name() {
    for c in ('\u{202A}'..='\u{202E}').chain('\u{2066}'..='\u{2069}') {
        let spoofed = format!("Service{c}gnp.exe");
        assert!(check_label("name", &spoofed, 64).is_err(), "{c:?}");
    }
    assert!(check_label("name", "Service gnp.exe", 64).is_ok());
}

#[test]
fn opaque_rejects_invisible_characters_too() {
    assert!(check_opaque("token", "\u{200B}", 64).is_err());
    assert!(check_opaque("token", "ab\u{202E}cd", 64).is_err());
    assert!(check_opaque("token", "abcd", 64).is_ok());
}

mod properties {
    use super::{check_label, check_opaque};
    use mairie360_api_lib::validation::is_invisible_format;
    use proptest::prelude::*;

    const INVISIBLE: &[char] = &[
        '\u{00AD}', '\u{061C}', '\u{180E}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}',
        '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2060}',
        '\u{2061}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{3164}', '\u{FEFF}', ' ',
        '\t', '\n', '\u{00A0}', '\u{2003}', '\u{3000}',
    ];

    proptest! {
        #[test]
        fn a_label_made_only_of_whitespace_or_format_characters_is_refused(
            chars in prop::collection::vec(prop::sample::select(INVISIBLE), 1..32)
        ) {
            let text: String = chars.into_iter().collect();
            prop_assert!(check_label("name", &text, 64).is_err());
        }

        #[test]
        fn a_label_with_a_visible_letter_is_kept(
            prefix in prop::collection::vec(prop::sample::select(&[' ', 'a', 'é', '1'][..]), 0..8),
        ) {
            let text: String = prefix.into_iter().chain(std::iter::once('x')).collect();
            prop_assert!(check_label("name", &text, 64).is_ok());
        }

        #[test]
        fn opaque_values_never_hold_a_format_character(text in "\\PC{0,32}") {
            let result = check_opaque("v", &text, 64);
            if text.chars().any(is_invisible_format) {
                prop_assert!(result.is_err());
            }
        }
    }
}
