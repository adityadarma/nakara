use nakara_core::FrameworkError;
use serde_json::Value;

use crate::contract::HeaderMap;

pub enum HttpError {
    Unauthorized(String),
    BadRequest(String),
    Forbidden(String),
    Conflict(String),
    NotFound(String),
    UnsupportedMediaType(String),
    /// 429: the client sent too many requests or attempts.
    TooManyRequests(String),
    Validation(Value),
    Internal(String),
    /// Another error plus response headers, such as `WWW-Authenticate` or
    /// `Retry-After`. Build it with `HttpError::with_headers`.
    WithHeaders {
        error: Box<HttpError>,
        headers: HeaderMap,
    },
}

pub type HttpResult<T> = Result<T, HttpError>;

impl HttpError {
    /// Converts an unexpected application error to a safe HTTP 500 response.
    /// The cause is redacted before logging and is never returned to clients.
    pub fn internal(error: impl std::fmt::Display) -> Self {
        Self::Internal(error.to_string())
    }

    /// Creates a 404 response with an application-defined public message.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    /// Creates a 400 response with an application-defined public message.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }

    /// Creates a 401 response with an application-defined public message.
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::Unauthorized(message.into())
    }

    /// Creates a 403 response with an application-defined public message.
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::Forbidden(message.into())
    }

    /// Creates a 409 response with an application-defined public message.
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }

    /// Adds `headers` to the response of this error. An empty map changes
    /// nothing.
    pub fn with_headers(self, headers: HeaderMap) -> Self {
        if headers.is_empty() {
            return self;
        }
        Self::WithHeaders {
            error: Box::new(self),
            headers,
        }
    }
}

impl std::fmt::Debug for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized(value) => f
                .debug_tuple("Unauthorized")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::BadRequest(value) => f
                .debug_tuple("BadRequest")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::Forbidden(value) => f
                .debug_tuple("Forbidden")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::Conflict(value) => f
                .debug_tuple("Conflict")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::NotFound(value) => f
                .debug_tuple("NotFound")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::UnsupportedMediaType(value) => f
                .debug_tuple("UnsupportedMediaType")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::TooManyRequests(value) => f
                .debug_tuple("TooManyRequests")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::Validation(value) => f
                .debug_tuple("Validation")
                .field(&nakara_core::telemetry::redact_json(value))
                .finish(),
            Self::Internal(value) => f
                .debug_tuple("Internal")
                .field(&nakara_core::telemetry::redact_text(value))
                .finish(),
            Self::WithHeaders { error, headers } => f
                .debug_struct("WithHeaders")
                .field("error", error)
                .field("headers", &headers.keys().collect::<Vec<_>>())
                .finish(),
        }
    }
}

/// Cache and queue calls fail with `anyhow::Error`, so `?` on them gives a
/// generic 500. The cause is redacted before logging and never returned.
impl From<anyhow::Error> for HttpError {
    fn from(error: anyhow::Error) -> Self {
        Self::internal(error)
    }
}

impl From<FrameworkError> for HttpError {
    fn from(error: FrameworkError) -> Self {
        Self::internal(error)
    }
}

#[cfg(test)]
#[path = "../tests/unit/error.rs"]
mod tests;
