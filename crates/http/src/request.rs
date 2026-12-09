//! Built-in request context: request ID, correlation scope, container task
//! scopes, and the completion event. Runs around every request regardless of
//! the server adapter.

use std::time::Instant;

use nakara_core::{Container, CorrelationId, telemetry::redact_url};
use tracing::Instrument;

use crate::{
    contract::{HeaderValue, HttpRequest, HttpResponse},
    dispatch::Endpoint,
};

pub const REQUEST_ID_HEADER: &str = "x-request-id";
pub const REQUEST_EVENTS: &str = "nakara_http::request";

/// Accepts a safe upstream request ID or creates one, exposes it as a
/// request extension and async `CorrelationId` context, returns it in the
/// response, and emits one safe completion event. Query credentials and
/// token-shaped path segments are redacted before `request_target` is
/// recorded. Headers and bodies are never logged.
pub(crate) async fn handle(
    endpoint: Endpoint,
    container: Container,
    mut request: HttpRequest,
) -> HttpResponse {
    let correlation = request
        .parts
        .headers
        .get(REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<CorrelationId>().ok())
        .unwrap_or_default();
    request.parts.extensions.insert(correlation.clone());

    let method = request.parts.method.clone();
    // The redacted target is only needed for the span, so skip building it
    // when no subscriber wants request spans.
    let span = if tracing::enabled!(target: REQUEST_EVENTS, tracing::Level::INFO) {
        let request_target = redact_url(
            request
                .parts
                .uri
                .path_and_query()
                .map_or("/", |target| target.as_str()),
        );
        tracing::info_span!(
            target: REQUEST_EVENTS,
            "http.request",
            correlation_id = %correlation,
            http_method = %method,
            request_target = %request_target,
        )
    } else {
        tracing::Span::none()
    };
    let id = correlation.clone();
    correlation
        .scope(
            async move {
                let started = Instant::now();
                let mut response = container.scoped(endpoint(request, container.clone())).await;
                response.parts.headers.insert(
                    REQUEST_ID_HEADER,
                    HeaderValue::from_str(id.as_str())
                        .expect("validated correlation ID is a header"),
                );
                tracing::info!(
                    target: REQUEST_EVENTS,
                    correlation_id = %id,
                    http_method = %method,
                    status = response.parts.status.as_u16(),
                    duration_ms = started.elapsed().as_millis() as u64,
                    "request completed"
                );
                response
            }
            .instrument(span),
        )
        .await
}

#[cfg(test)]
#[path = "../tests/unit/request.rs"]
mod tests;
