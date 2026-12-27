use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StorageErrorKind {
    InvalidPath,
    /// Write options, URL options, or a lifetime were rejected.
    InvalidOptions,
    NotFound,
    AlreadyExists,
    Unsupported,
    Backend,
}

/// Safe storage failure. It never includes local absolute paths, bucket
/// credentials, endpoints, SDK messages, or object contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageError {
    operation: &'static str,
    kind: StorageErrorKind,
    message: String,
}

impl StorageError {
    pub fn new(
        operation: &'static str,
        kind: StorageErrorKind,
        message: impl Into<String>,
    ) -> Self {
        Self {
            operation,
            kind,
            message: nakara_core::telemetry::redact_text(&message.into()),
        }
    }

    pub fn invalid_path(message: impl Into<String>) -> Self {
        Self::new("path", StorageErrorKind::InvalidPath, message)
    }

    pub fn not_found(operation: &'static str) -> Self {
        Self::new(operation, StorageErrorKind::NotFound, "object not found")
    }

    /// The driver or this disk's configuration does not offer `operation`.
    pub fn unsupported(operation: &'static str, message: impl Into<String>) -> Self {
        Self::new(operation, StorageErrorKind::Unsupported, message)
    }

    /// The caller's `StorageReader` failed while it was being consumed.
    pub fn source_failed(operation: &'static str) -> Self {
        Self::new(
            operation,
            StorageErrorKind::Backend,
            "reading the source stream failed",
        )
    }

    pub fn backend(operation: &'static str) -> Self {
        Self::new(
            operation,
            StorageErrorKind::Backend,
            "backend operation failed",
        )
    }

    pub fn kind(&self) -> StorageErrorKind {
        self.kind
    }

    pub fn operation(&self) -> &'static str {
        self.operation
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "storage {}: {}", self.operation, self.message)
    }
}

impl std::error::Error for StorageError {}

/// Lets handlers use `?` on storage calls. A missing object is 404 and an
/// existing one is 409, both with a fixed message. Every other kind is a
/// generic 500: the cause never reaches the client.
#[cfg(feature = "http")]
impl From<StorageError> for nakara_http::HttpError {
    fn from(error: StorageError) -> Self {
        match error.kind {
            StorageErrorKind::NotFound => Self::NotFound("not found".into()),
            StorageErrorKind::AlreadyExists => Self::Conflict("already exists".into()),
            _ => Self::internal(error),
        }
    }
}

#[cfg(all(test, feature = "http"))]
#[path = "../tests/unit/error.rs"]
mod tests;
