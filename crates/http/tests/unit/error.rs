// Compiled as a child module to retain access to crate-private details.
use std::{
    io,
    sync::{Arc, Mutex},
};

use crate::{IntoResponse, contract::StatusCode};
use tracing_subscriber::fmt::MakeWriter;

use super::*;

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

struct Writer(Buffer);

impl io::Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Buffer {
    type Writer = Writer;

    fn make_writer(&'a self) -> Self::Writer {
        Writer(self.clone())
    }
}

#[test]
fn internal_error_log_redacts_credentials() {
    let buffer = Buffer::default();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(buffer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let response = HttpError::Internal(
                "Authorization: Bearer bearer-token postgres://admin:supersecret@db/app?token=query-secret"
                    .into(),
            )
            .into_response();
        assert_eq!(response.parts.status, StatusCode::INTERNAL_SERVER_ERROR);
    });
    let visible = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
    for secret in ["bearer-token", "supersecret", "query-secret"] {
        assert!(!visible.contains(secret), "{visible}");
    }
    assert!(visible.contains(nakara_core::telemetry::REDACTED));

    let debug = format!(
        "{:?}",
        HttpError::Validation(serde_json::json!({
            "password_hint": "supersecret",
            "safe": "visible",
        }))
    );
    assert!(!debug.contains("supersecret"), "{debug}");
    assert!(debug.contains("visible"));
}

#[test]
fn headers_are_added_to_the_error_response() {
    use crate::contract::{HeaderMap, HeaderValue, header};

    let mut headers = HeaderMap::new();
    headers.insert(header::RETRY_AFTER, HeaderValue::from(30u64));
    let response = HttpError::TooManyRequests("slow down".into())
        .with_headers(headers)
        .into_response();
    assert_eq!(response.parts.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.parts.headers[header::RETRY_AFTER], "30");
    assert_eq!(
        response.parts.headers[header::CONTENT_TYPE],
        "application/json"
    );
}

#[test]
fn constructors_build_the_variant_of_their_status() {
    for (error, status) in [
        (HttpError::bad_request("x"), StatusCode::BAD_REQUEST),
        (HttpError::unauthorized("x"), StatusCode::UNAUTHORIZED),
        (HttpError::forbidden("x"), StatusCode::FORBIDDEN),
        (HttpError::not_found("x"), StatusCode::NOT_FOUND),
        (HttpError::conflict("x"), StatusCode::CONFLICT),
    ] {
        let response = error.into_response();
        assert_eq!(response.parts.status, status);
        assert_eq!(&response.body[..], br#"{"error":{"message":"x"}}"#);
    }
}

#[test]
fn empty_headers_leave_the_error_unwrapped() {
    use crate::contract::HeaderMap;

    assert!(matches!(
        HttpError::not_found("x").with_headers(HeaderMap::new()),
        HttpError::NotFound(_)
    ));
}

#[test]
fn an_anyhow_error_is_a_server_error_that_hides_its_cause() {
    let response =
        HttpError::from(anyhow::anyhow!("redis://admin:supersecret@host down")).into_response();
    assert_eq!(response.parts.status, StatusCode::INTERNAL_SERVER_ERROR);
    let body = String::from_utf8(response.body.to_vec()).unwrap();
    assert!(!body.contains("supersecret"), "{body}");
    assert!(body.contains("internal server error"), "{body}");
}
