use std::{collections::BTreeMap, fmt, str::FromStr, time::Duration};

use crate::{StorageError, StorageErrorKind};

/// Object visibility. `local` maps it to file permissions
/// (`0644`/`0600`), `s3` to the `public-read`/`private` canned ACL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    Public,
    Private,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Visibility {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "public" => Ok(Self::Public),
            "private" => Ok(Self::Private),
            _ => Err("visibility must be `public` or `private`".into()),
        }
    }
}

/// Optional object attributes supplied on write. `local` applies only
/// `visibility`; `s3` stores every attribute on the object. When
/// `content_type` is unset, S3 writes guess it from the file extension.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteOptions {
    pub content_type: Option<String>,
    /// Overrides the disk's default visibility for this object.
    pub visibility: Option<Visibility>,
    pub cache_control: Option<String>,
    pub content_disposition: Option<String>,
    /// User metadata (`x-amz-meta-*` on S3). Keys are `a-z`, `0-9`, `-`;
    /// values are printable ASCII; keys and values total at most 2 KiB.
    pub metadata: BTreeMap<String, String>,
}

impl WriteOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    pub fn visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = Some(visibility);
        self
    }

    pub fn cache_control(mut self, cache_control: impl Into<String>) -> Self {
        self.cache_control = Some(cache_control.into());
        self
    }

    pub fn content_disposition(mut self, content_disposition: impl Into<String>) -> Self {
        self.content_disposition = Some(content_disposition.into());
        self
    }

    pub fn metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    /// Rejects values that could break or inject HTTP headers.
    pub fn validate(&self, operation: &'static str) -> Result<(), StorageError> {
        header_value(operation, "content type", self.content_type.as_deref(), 255)?;
        header_value(
            operation,
            "cache control",
            self.cache_control.as_deref(),
            1024,
        )?;
        header_value(
            operation,
            "content disposition",
            self.content_disposition.as_deref(),
            1024,
        )?;
        let mut total = 0;
        for (key, value) in &self.metadata {
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err(invalid(
                    operation,
                    "metadata keys must be non-empty and use only a-z, 0-9, or -",
                ));
            }
            if !printable(value) {
                return Err(invalid(
                    operation,
                    "metadata values must be printable ASCII",
                ));
            }
            total += key.len() + value.len();
        }
        if total > 2048 {
            return Err(invalid(operation, "metadata must total at most 2048 bytes"));
        }
        Ok(())
    }
}

/// Response overrides for a temporary download URL.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemporaryUrlOptions {
    pub response_content_type: Option<String>,
    /// For example `attachment; filename="report.pdf"`.
    pub response_content_disposition: Option<String>,
}

impl TemporaryUrlOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn response_content_type(mut self, content_type: impl Into<String>) -> Self {
        self.response_content_type = Some(content_type.into());
        self
    }

    pub fn response_content_disposition(mut self, disposition: impl Into<String>) -> Self {
        self.response_content_disposition = Some(disposition.into());
        self
    }

    pub fn validate(&self, operation: &'static str) -> Result<(), StorageError> {
        header_value(
            operation,
            "response content type",
            self.response_content_type.as_deref(),
            255,
        )?;
        header_value(
            operation,
            "response content disposition",
            self.response_content_disposition.as_deref(),
            1024,
        )
    }
}

/// A signed upload request. The client must send `method` to `url` with
/// every header in `headers`, otherwise the signature does not match.
#[derive(Clone, PartialEq, Eq)]
pub struct TemporaryUploadUrl {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
}

impl fmt::Debug for TemporaryUploadUrl {
    // The URL carries a signature that grants access until it expires.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TemporaryUploadUrl")
            .field("url", &"[REDACTED]")
            .field("method", &self.method)
            .field("headers", &self.headers)
            .finish()
    }
}

/// SigV4 presigned URLs are valid for 1 second to 7 days.
pub const MAX_TEMPORARY_URL_LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[cfg_attr(not(feature = "s3"), allow(dead_code))]
pub(crate) fn expiry(operation: &'static str, expires: Duration) -> Result<Duration, StorageError> {
    if expires < Duration::from_secs(1) || expires > MAX_TEMPORARY_URL_LIFETIME {
        return Err(invalid(
            operation,
            "temporary URL lifetime must be between 1 second and 7 days",
        ));
    }
    Ok(expires)
}

/// Guesses a MIME type from the object's extension.
pub(crate) fn guess_content_type(path: &str) -> Option<String> {
    mime_guess::from_path(path)
        .first()
        .map(|mime| mime.essence_str().to_owned())
}

fn header_value(
    operation: &'static str,
    field: &str,
    value: Option<&str>,
    max: usize,
) -> Result<(), StorageError> {
    match value {
        Some(value) if value.is_empty() || value.len() > max || !printable(value) => Err(invalid(
            operation,
            format!("{field} must be 1-{max} printable ASCII characters"),
        )),
        _ => Ok(()),
    }
}

fn printable(value: &str) -> bool {
    value.bytes().all(|b| (0x20..0x7f).contains(&b))
}

fn invalid(operation: &'static str, message: impl Into<String>) -> StorageError {
    StorageError::new(operation, StorageErrorKind::InvalidOptions, message)
}
#[cfg(test)]
#[path = "../tests/unit/options.rs"]
mod tests;
