use super::FeatureGate;

/// Hides the routes it wraps while the flag `name` is off.
///
/// While the flag is off it answers before the handler runs, with exactly what actix answers for
/// a path no route matches: a `404` with no body and no content type (the API's `DefaultHeaders`
/// then complete both alike). While the flag is on it lets the requests through untouched. Routes
/// it does not wrap are not affected.
///
/// ```ignore
/// cfg.service(
///     web::scope("/reports")
///         .wrap(feature_gate("monthly-reports"))
///         .configure(reports::config),
/// );
/// ```
///
/// The flags come from the `web::Data<FeatureFlags>` (or a plain `FeatureFlags`) registered in
/// app data; without it every gated route answers `404` and an error is logged.
///
/// **Order with `JwtMiddleware`.** Mount the gate *inside* the `/api` scope that `JwtMiddleware`
/// wraps (on the feature's own scope or resource, as above): the token is then checked first,
/// so a disabled feature answers exactly like a path the API does not serve (`401` without a
/// valid token, the same empty `404` with one) and reveals nothing more. Its rights checks
/// (`access_guard_middleware`, `AdminUser`, …) only run once the feature is on.
///
/// **Methods go on the routes.** Declare the method of a gated route on the route
/// (`.route("/x", web::get().to(..))`, or `web::resource("/x").wrap(..).route(web::get().to(..))`):
/// the gate then also wraps the `405` a wrong method would get, and the feature stays hidden.
/// A guard on the gated resource itself (`web::resource("/x").guard(guard::Get())`) is checked
/// by actix before any middleware, so a wrong method answers `405` whatever the flag and tells
/// the caller the path exists.
///
/// # Panics
///
/// When `name` is not a valid flag name ([`super::is_valid_flag_name`]): such a flag could never
/// be enabled, so the mistake is caught by the first test that builds the app.
#[must_use]
pub fn feature_gate(name: &'static str) -> FeatureGate {
    FeatureGate::new(name)
}
