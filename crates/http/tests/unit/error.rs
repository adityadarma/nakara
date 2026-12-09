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
