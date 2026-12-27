use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailErrorKind {
    InvalidMessage,
    Transport,
}

/// Safe failure: never includes credentials, addresses, body, or backend errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailError {
    kind: MailErrorKind,
}

impl MailError {
    pub fn invalid_message() -> Self {
        Self {
            kind: MailErrorKind::InvalidMessage,
        }
    }

    pub fn transport() -> Self {
        Self {
            kind: MailErrorKind::Transport,
        }
    }

    pub fn kind(&self) -> MailErrorKind {
        self.kind
    }
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            MailErrorKind::InvalidMessage => f.write_str("mail: invalid message"),
            MailErrorKind::Transport => f.write_str("mail: transport failed"),
        }
    }
}

impl std::error::Error for MailError {}

/// Lets handlers use `?` on mail calls. Every kind is a generic 500.
#[cfg(feature = "http")]
impl From<MailError> for nakara_http::HttpError {
    fn from(error: MailError) -> Self {
        Self::internal(error)
    }
}
