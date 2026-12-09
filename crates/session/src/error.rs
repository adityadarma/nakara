use std::fmt;

use nakara_http::HttpError;

/// Storage, encoding, or setup failure. Responds with 500; the message is
/// logged, not sent.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionError {
    message: String,
    unsupported: bool,
}

impl SessionError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unsupported: false,
        }
    }

    /// A store does not support an optional operation such as `prune`.
    /// `reason` is for the operator, for example "this store does not
    /// implement it".
    pub fn unsupported(operation: &str, reason: &str) -> Self {
        Self {
            message: format!("{operation} is not supported: {reason}"),
            unsupported: true,
        }
    }

    /// Whether this error comes from `SessionError::unsupported`.
    pub fn is_unsupported(&self) -> bool {
        self.unsupported
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "session: {}",
            nakara_core::telemetry::redact_text(&self.message)
        )
    }
}

impl fmt::Debug for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionError")
            .field(
                "message",
                &nakara_core::telemetry::redact_text(&self.message),
            )
            .field("unsupported", &self.unsupported)
            .finish()
    }
}

impl std::error::Error for SessionError {}

impl From<String> for SessionError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for SessionError {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}

impl From<SessionError> for HttpError {
    fn from(error: SessionError) -> Self {
        Self::Internal(error.to_string())
    }
}

#[cfg(test)]
#[path = "../tests/unit/error.rs"]
mod tests;
