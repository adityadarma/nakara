//! Server adapter boundary. `HttpKernel` builds one server-neutral
//! [`HttpService`]; an adapter converts its native requests to
//! [`HttpRequest`], calls the service, and writes the [`HttpResponse`] back.

use std::{future::Future, pin::Pin};

use nakara_core::{Container, EventBus};

use crate::{
    HttpEvent,
    contract::{HttpRequest, HttpResponse},
    dispatch::Endpoint,
};

#[cfg(feature = "actix")]
mod actix;
#[cfg(feature = "axum")]
mod axum;

#[cfg(feature = "actix")]
pub use self::actix::ActixAdapter;
#[cfg(feature = "axum")]
pub use self::axum::AxumAdapter;

/// Future returned by [`HttpServerAdapter::serve`].
pub type ServeFuture<'a> = Pin<Box<dyn Future<Output = std::io::Result<()>> + Send + 'a>>;

/// A web server that runs a Nakara application. Selected with
/// `HttpKernel::adapter`; with the default `axum` feature the kernel uses
/// `AxumAdapter` unless another adapter is selected. With only the `actix`
/// feature it uses `ActixAdapter`.
pub trait HttpServerAdapter: Send + Sync + 'static {
    fn name(&self) -> &'static str;

    /// Binds `address` and serves `service` until the adapter's shutdown
    /// signal (SIGINT/SIGTERM for the built-in adapter). The kernel shuts the
    /// module lifecycle down after this returns.
    fn serve<'a>(&'a self, address: &'a str, service: HttpService) -> ServeFuture<'a>;
}

/// The complete request pipeline of one application: request ID and
/// correlation scope, container task scopes, global middleware, routing,
/// route middleware, and controllers. Cheap to clone; one clone per
/// connection or worker is fine.
#[derive(Clone)]
pub struct HttpService {
    endpoint: Endpoint,
    container: Container,
    events: EventBus<HttpEvent>,
}

impl HttpService {
    pub(crate) fn new(
        endpoint: Endpoint,
        container: Container,
        events: EventBus<HttpEvent>,
    ) -> Self {
        Self {
            endpoint,
            container,
            events,
        }
    }

    /// Listeners of the `HttpEvent`s of every request. Delivery is on only
    /// when `ServerConfig::events` is `true`.
    pub fn events(&self) -> &EventBus<HttpEvent> {
        &self.events
    }

    /// The response for a request that an adapter refuses before the
    /// pipeline runs, such as a body over the limit. It is the same error
    /// as any other: raw JSON, or the page for a browser, and the
    /// application's `error_json` hook applies.
    pub fn reject(
        &self,
        request: &crate::contract::RequestParts,
        status: crate::contract::StatusCode,
        message: &str,
    ) -> HttpResponse {
        let body = serde_json::json!({ "error": { "message": message } });
        crate::error_page::finish(
            crate::error_page::json_error(status, body),
            &self.container,
            request.headers.get(crate::contract::header::ACCEPT),
            &request.method,
            request.uri.path(),
        )
    }

    /// Handles one buffered request. Adapters must enforce
    /// [`DEFAULT_BODY_LIMIT`](crate::contract::DEFAULT_BODY_LIMIT) while
    /// buffering the native body.
    pub fn call(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = HttpResponse> + Send + 'static {
        crate::request::handle(
            self.endpoint.clone(),
            self.container.clone(),
            self.events.clone(),
            request,
        )
    }
}
