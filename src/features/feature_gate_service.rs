use std::future::ready;
use std::rc::Rc;

use actix_web::{
    body::EitherBody,
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse},
    web, Error, HttpResponse,
};
use futures_util::future::LocalBoxFuture;

use super::FeatureFlags;

/// The service [`super::FeatureGate`] builds.
pub struct FeatureGateService<S> {
    service: Rc<S>,
    name: &'static str,
}

impl<S> FeatureGateService<S> {
    /// Wraps `service` behind the flag `name` (checked by [`super::FeatureGate::new`]).
    pub(super) fn new(service: S, name: &'static str) -> Self {
        Self {
            service: Rc::new(service),
            name,
        }
    }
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
            // What actix answers for a path no route matches: same status, no body, no type.
            let response = HttpResponse::NotFound().finish();
            return Box::pin(ready(Ok(req.into_response(response).map_into_right_body())));
        }
        let service = Rc::clone(&self.service);
        Box::pin(async move { Ok(service.call(req).await?.map_into_left_body()) })
    }
}
