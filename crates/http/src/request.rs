//! Built-in request context: request ID, correlation scope, container task
//! scopes, and the completion event. Runs around every request regardless of
//! the server adapter.

use std::time::Instant;

use nakara_core::{Container, CorrelationId, EventBus, telemetry::redact_url};
use tracing::Instrument;

use crate::{
    HttpEvent, RequestInfo,
    contract::{HeaderValue, HttpRequest, HttpResponse, Method, Uri},
    dispatch::Endpoint,
};

pub const REQUEST_ID_HEADER: &str = "x-request-id";
pub const REQUEST_EVENTS: &str = "nakara_http::request";

/// Paths that probes call every few seconds. Their completion event is
/// logged at `debug` so health checks do not flood the log.
const QUIET_PATHS: [&str; 2] = ["/health", "/up"];

/// Accepts a safe upstream request ID or creates one, exposes it as a
/// request extension and async `CorrelationId` context, returns it in the
/// response, and emits one completion event per request. The event level
/// follows the status: 5xx `error`, 4xx `warn`, everything else `info`
/// (`debug` for the quiet paths). Query credentials and token-shaped path
/// segments are redacted before `request_target` is recorded. Headers and
/// bodies are never logged. When `events` is enabled and has listeners, it
/// also emits `HttpEvent::Started` and `HttpEvent::Completed`.
pub(crate) async fn handle(
    endpoint: Endpoint,
    container: Container,
    events: EventBus<HttpEvent>,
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
    let uri = request.parts.uri.clone();
    let accept = request
        .parts
        .headers
        .get(crate::contract::header::ACCEPT)
        .cloned();
    // The span carries only the ID, so events inside the request (database
    // errors, internal errors) show which request they belong to. It is
    // skipped when no subscriber wants even `error` events.
    let span = if tracing::enabled!(target: REQUEST_EVENTS, tracing::Level::ERROR) {
        tracing::error_span!(target: REQUEST_EVENTS, "http.request", correlation_id = %correlation)
    } else {
        tracing::Span::none()
    };

    let id = correlation.clone();
    correlation
        .scope(
            async move {
                let info = || RequestInfo {
                    method: method.clone(),
                    target: request_target(&uri),
                    correlation_id: id.clone(),
                };
                events.emit_with(|| HttpEvent::Started(info()));
                let started = Instant::now();
                let response = container.scoped(endpoint(request, container.clone())).await;
                let mut response = crate::error_page::finish(
                    response,
                    &container,
                    accept.as_ref(),
                    &method,
                    uri.path(),
                );
                response.parts.headers.insert(
                    REQUEST_ID_HEADER,
                    HeaderValue::from_str(id.as_str())
                        .expect("validated correlation ID is a header"),
                );
                let status = response.parts.status.as_u16();
                let duration = started.elapsed();
                log_completed(&method, &uri, status, duration.as_millis() as u64);
                events.emit_with(|| HttpEvent::Completed {
                    request: info(),
                    status,
                    duration,
                });
                response
            }
            .instrument(span),
        )
        .await
}

fn request_target(uri: &Uri) -> String {
    redact_url(uri.path_and_query().map_or("/", |target| target.as_str()))
}

/// The target is redacted only when the event is enabled: `tracing` evaluates
/// field expressions after the level check.
fn log_completed(method: &Method, uri: &Uri, status: u16, duration_ms: u64) {
    macro_rules! completed {
        ($level:expr) => {
            tracing::event!(
                target: REQUEST_EVENTS,
                $level,
                http_method = %method,
                request_target = %request_target(uri),
                status,
                duration_ms,
                "request completed"
            )
        };
    }
    if status >= 500 {
        completed!(tracing::Level::ERROR)
    } else if status >= 400 {
        completed!(tracing::Level::WARN)
    } else if QUIET_PATHS.contains(&uri.path()) {
        completed!(tracing::Level::DEBUG)
    } else {
        completed!(tracing::Level::INFO)
    }
}

#[cfg(test)]
#[path = "../tests/unit/request.rs"]
mod tests;
