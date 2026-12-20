use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewErrorKind {
    /// The template name is empty or contains characters outside `a-z A-Z 0-9 _ - .`.
    InvalidName,
    NotFound,
    /// The template failed to compile or render.
    Render,
    /// `View::render` was called before a `ViewProvider` booted.
    Unavailable,
}

/// The message names the template and the problem, never the context values.
#[derive(Debug)]
pub struct ViewError {
    kind: ViewErrorKind,
    message: String,
}

impl ViewError {
    pub(crate) fn new(kind: ViewErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> ViewErrorKind {
        self.kind
    }
}

impl From<minijinja::Error> for ViewError {
    fn from(error: minijinja::Error) -> Self {
        let kind = match error.kind() {
            minijinja::ErrorKind::TemplateNotFound => ViewErrorKind::NotFound,
            _ => ViewErrorKind::Render,
        };
        // `Display` carries the error kind, template name, and line, not the data.
        Self::new(kind, error.to_string())
    }
}

impl fmt::Display for ViewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "view: {}", self.message)
    }
}

impl std::error::Error for ViewError {}
