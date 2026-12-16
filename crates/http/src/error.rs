use nakara_core::FrameworkError;
use serde_json::Value;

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
        }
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
