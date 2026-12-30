//! What the framework answers for an error. The body of every error response
//! the framework makes is raw JSON (`{"error":{"message":..}}`). A browser
//! that asks for `text/html` gets a page instead, one file per status in
//! `src/error_pages/`. The application changes either one:
//!
//! - JSON: `HttpKernel::error_json` receives the status and the raw body and
//!   returns the body to send.
//! - HTML: with the `view` crate, `views/errors/<status>.html` replaces the
//!   page of that status.

use std::sync::Arc;

use nakara_core::Container;
use serde_json::Value;

use crate::contract::{
    HeaderValue, HttpResponse, Method, StatusCode,
    header::{CONTENT_LENGTH, CONTENT_TYPE},
};
use crate::dispatch::response;

const LAYOUT: &str = include_str!("error_pages/layout.html");
const GENERIC: &str = include_str!("error_pages/error.html");

/// The built-in page content of `status`, one file per status.
fn content(status: u16) -> &'static str {
    match status {
        400 => include_str!("error_pages/400.html"),
        401 => include_str!("error_pages/401.html"),
        403 => include_str!("error_pages/403.html"),
        404 => include_str!("error_pages/404.html"),
        405 => include_str!("error_pages/405.html"),
        409 => include_str!("error_pages/409.html"),
        429 => include_str!("error_pages/429.html"),
        500 => include_str!("error_pages/500.html"),
        503 => include_str!("error_pages/503.html"),
        504 => include_str!("error_pages/504.html"),
        _ => GENERIC,
    }
}

/// The raw error the framework made, as `ErrorFormatter` receives it.
#[derive(Debug, Clone)]
pub struct ErrorInfo {
    pub status: StatusCode,
    /// The JSON body of the framework, before any change:
    /// `{"error":{"message":..}}`, or `{"message":..,"errors":{..}}` for 422.
    pub body: Value,
    pub method: Method,
    pub path: String,
}

/// Set with `HttpKernel::error_json`.
#[derive(Clone)]
pub(crate) struct ErrorFormatter(pub(crate) Arc<dyn Fn(&ErrorInfo) -> Value + Send + Sync>);

/// Renders the application's own page for an error, or `None` to use the
/// built-in one. `ViewProvider` binds it, so `views/errors/<status>.html`
/// replaces the built-in page of that status. The arguments are the status
/// and the public message of the error.
#[derive(Clone)]
pub struct ErrorTemplates(Arc<TemplateFn>);

type TemplateFn = dyn Fn(StatusCode, &str) -> Option<String> + Send + Sync;

impl ErrorTemplates {
    pub fn new<F>(render: F) -> Self
    where
        F: Fn(StatusCode, &str) -> Option<String> + Send + Sync + 'static,
    {
        Self(Arc::new(render))
    }

    /// The application's page for `status`, or `None` for the built-in one.
    pub fn render(&self, status: StatusCode, message: &str) -> Option<String> {
        (self.0)(status, message)
    }
}

/// Marks a response as a framework error, so `finish` knows which responses
/// to change. The marker keeps the raw body.
#[derive(Clone)]
struct Marker(Value);

/// A JSON error response with the raw `body`.
pub(crate) fn json_error(status: StatusCode, body: Value) -> HttpResponse {
    let bytes = serde_json::to_vec(&body).expect("JSON value serializes");
    let mut response = response(status, bytes, Some("application/json"));
    response.parts.extensions.insert(Marker(body));
    response
}

/// True when `Accept` asks for `text/html` and does not name JSON, as a
/// browser does. `fetch` and `curl` send `*/*` or JSON.
fn wants_html(accept: Option<&HeaderValue>) -> bool {
    let accept = accept
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    accept.contains("text/html") && !accept.contains("json")
}

fn public_message(body: &Value) -> &str {
    body.pointer("/error/message")
        .or_else(|| body.get("message"))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn page(status: StatusCode, message: &str, container: &Container) -> String {
    if let Some(templates) = container.get::<ErrorTemplates>()
        && let Some(html) = templates.render(status, message)
    {
        return html;
    }
    LAYOUT
        .replace("%CONTENT%", content(status.as_u16()))
        .replace("%STATUS%", status.as_str())
        .replace("%TITLE%", status.canonical_reason().unwrap_or("Error"))
}

/// Applies the page or the application's JSON to a framework error. Any other
/// response, and an error whose body a middleware already changed, is
/// returned as it is.
pub(crate) fn finish(
    mut response: HttpResponse,
    container: &Container,
    accept: Option<&HeaderValue>,
    method: &Method,
    path: &str,
) -> HttpResponse {
    let Some(Marker(raw)) = response.parts.extensions.remove::<Marker>() else {
        return response;
    };
    let unchanged = serde_json::to_vec(&raw).is_ok_and(|bytes| bytes == response.body.as_ref());
    if !unchanged {
        return response;
    }
    let status = response.parts.status;
    let (body, content_type) = if wants_html(accept) {
        let html = page(status, public_message(&raw), container);
        (html.into_bytes(), "text/html; charset=utf-8")
    } else if let Some(formatter) = container.get::<ErrorFormatter>() {
        let info = ErrorInfo {
            status,
            body: raw,
            method: method.clone(),
            path: path.to_owned(),
        };
        let value = (formatter.0)(&info);
        match serde_json::to_vec(&value) {
            Ok(bytes) => (bytes, "application/json"),
            Err(_) => return response,
        }
    } else {
        return response;
    };
    response.body = body.into();
    response
        .parts
        .headers
        .insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    response.parts.headers.remove(CONTENT_LENGTH);
    response
}

#[cfg(test)]
#[path = "../tests/unit/error_page.rs"]
mod tests;
