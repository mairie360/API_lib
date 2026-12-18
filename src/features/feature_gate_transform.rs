use std::future::{ready, Ready};

use actix_web::{
    body::EitherBody,
    dev::{Service, ServiceRequest, ServiceResponse, Transform},
    Error,
};

use super::{is_valid_flag_name, FeatureGateService};

/// The middleware of [`super::feature_gate`].
#[derive(Debug, Clone, Copy)]
pub struct FeatureGate {
    name: &'static str,
}

impl FeatureGate {
    /// See [`super::feature_gate`].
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
        ready(Ok(FeatureGateService::new(service, self.name)))
    }
}
