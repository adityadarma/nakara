//! HTTP request events for listeners registered by the application.
//!
//! Register listeners with `HttpKernel::listen`, or with
//! `HttpService::events().listen(..)`. Events are delivered only when
//! `ServerConfig::events` is `true` (`HTTP_EVENTS`). They run in the request
//! task, so keep listeners short.
//!
//! Events never carry headers, bodies, cookies, or tokens. The target passes
//! through the framework's URL redaction, like the `nakara_http::request`
//! log event.

use std::time::Duration;

use nakara_core::CorrelationId;

use crate::contract::Method;

/// Identifies one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestInfo {
    pub method: Method,
    /// Path and query, with credentials and token-shaped segments redacted.
    pub target: String,
    pub correlation_id: CorrelationId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpEvent {
    /// The request reached the pipeline, before middleware and routing.
    Started(RequestInfo),
    /// A response was produced, including error responses and 404s.
    Completed {
        request: RequestInfo,
        status: u16,
        duration: Duration,
    },
}

impl HttpEvent {
    pub fn request(&self) -> &RequestInfo {
        match self {
            Self::Started(request) | Self::Completed { request, .. } => request,
        }
    }
}
