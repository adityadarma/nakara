use std::fmt;

/// Maximum persisted/operator-visible error message length in Unicode
/// scalar values. Long upstream messages often contain payloads or dumps;
/// failed jobs need only a short actionable summary.
pub const MAX_JOB_ERROR_MESSAGE: usize = 256;
/// Maximum stable code length.
pub const MAX_JOB_ERROR_CODE: usize = 64;

/// A job failure split into an operator-safe representation and an optional
/// internal cause. Only `code` and `message` may be logged, persisted in
/// `Envelope::last_error`, or printed by `queue:failed`. The source is kept
/// in memory for application telemetry that applies its own redaction; its
/// `Display` and `Debug` representations never expose the source.
pub struct JobError {
    code: String,
    message: String,
    source: Option<anyhow::Error>,
}

impl JobError {
    /// Creates an operator-safe error. Invalid code characters become `_`;
    /// control characters and line breaks in `message` become spaces, runs
    /// of whitespace collapse, and the message is truncated.
    pub fn new(code: impl AsRef<str>, message: impl AsRef<str>) -> Self {
        Self {
            code: safe_code(code.as_ref()),
            message: safe_message(message.as_ref()),
            source: None,
        }
    }

    /// Adds an internal cause. It is deliberately omitted from `Display`,
    /// `Debug`, persisted jobs, logs, and CLI output.
    pub fn with_source(mut self, source: impl Into<anyhow::Error>) -> Self {
        self.source = Some(source.into());
        self
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// Safe string persisted in `Envelope::last_error`.
    pub fn persisted(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }

    /// Internal cause for an application telemetry sink. Never format this
    /// into queue logs without applying that sink's redaction policy.
    pub fn source(&self) -> Option<&anyhow::Error> {
        self.source.as_ref()
    }
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl fmt::Debug for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobError")
            .field("code", &self.code)
            .field("message", &self.message)
            .field("has_source", &self.source.is_some())
            .finish()
    }
}

impl std::error::Error for JobError {}

/// Conversion for existing handlers that use `anyhow`. It intentionally
/// discards the original Display text from the safe surface. Prefer
/// `JobError::new(code, safe_message).with_source(error)` for useful output.
impl From<anyhow::Error> for JobError {
    fn from(source: anyhow::Error) -> Self {
        Self::new("job_failed", "job failed").with_source(source)
    }
}

fn safe_code(value: &str) -> String {
    let mut code = value
        .chars()
        .take(MAX_JOB_ERROR_CODE)
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.') {
                c
            } else if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    while code.contains("__") {
        code = code.replace("__", "_");
    }
    let code = code.trim_matches('_');
    if code.is_empty() {
        "job_failed".into()
    } else {
        code.into()
    }
}

fn safe_message(value: &str) -> String {
    let normalized = nakara_core::telemetry::redact_text(value);
    let collapsed = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut message = collapsed
        .chars()
        .take(MAX_JOB_ERROR_MESSAGE)
        .collect::<String>();
    if message.is_empty() {
        message = "job failed".into();
    }
    message
}
#[cfg(test)]
#[path = "../tests/unit/error.rs"]
mod tests;
