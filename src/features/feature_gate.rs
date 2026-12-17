use std::future::{ready, Ready};
use std::rc::Rc;

use actix_web::{
    body::EitherBody,
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform},
    http::header::ContentType,
    web, Error, HttpResponse,
};
use futures_util::future::LocalBoxFuture;

use super::{is_valid_flag_name, FeatureFlags};

/// Body of the `404` a disabled feature answers.
pub const FEATURE_DISABLED_BODY: &str = "Not found";

/// Hides the routes it wraps while the flag `name` is off.
///
/// It answers `404 Not found` (`text/plain; charset=utf-8`) before the handler runs while the
/// flag is off, and lets the requests through untouched while it is on. Routes it does not wrap
/// are not affected.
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
/// valid token, `404` with one) and reveals nothing more. Its rights checks
/// (`access_guard_middleware`, `AdminUser`, …) only run once the feature is on.
///
/// # Panics
///
/// When `name` is not a valid flag name ([`super::is_valid_flag_name`]): such a flag could never
/// be enabled, so the mistake is caught by the first test that builds the app.
#[must_use]
pub fn feature_gate(name: &'static str) -> FeatureGate {
    FeatureGate::new(name)
}

/// The middleware of [`feature_gate`].
#[derive(Debug, Clone, Copy)]
pub struct FeatureGate {
    name: &'static str,
}

impl FeatureGate {
    /// See [`feature_gate`].
    ///
    /// # Panics
    ///
    /// When `name` is not a valid flag name.
    #[must_use]
    pub fn new(name: &'static str) -> Self {
        assert!(
            is_valid_flag_name(name),
            "invalid feature flag name {name:?}: lowercase kebab-case, never a ticket number"
        );
        Self { name }
    }

    /// The flag this gate checks.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl<S, B> Transform<S, ServiceRequest> for FeatureGate
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type InitError = ();
    type Transform = FeatureGateService<S>;
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(FeatureGateService {
            service: Rc::new(service),
            name: self.name,
        }))
    }
}

/// The service [`FeatureGate`] builds.
pub struct FeatureGateService<S> {
    service: Rc<S>,
    name: &'static str,
}

/// Whether the request's app data enables `name`; `false` (and an error) without any.
fn enabled_for(req: &ServiceRequest, name: &str) -> bool {
    if let Some(flags) = req.app_data::<web::Data<FeatureFlags>>() {
        return flags.is_enabled(name);
    }
    if let Some(flags) = req.app_data::<FeatureFlags>() {
        return flags.is_enabled(name);
    }
    tracing::error!(
        flag = name,
        "feature_gate without FeatureFlags in app data: feature disabled"
    );
    false
}

impl<S, B> Service<ServiceRequest> for FeatureGateService<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        if !enabled_for(&req, self.name) {
            let response = HttpResponse::NotFound()
                .content_type(ContentType::plaintext())
                .body(FEATURE_DISABLED_BODY);
            return Box::pin(ready(Ok(req.into_response(response).map_into_right_body())));
        }
        let service = Rc::clone(&self.service);
        Box::pin(async move { Ok(service.call(req).await?.map_into_left_body()) })
    }
}
