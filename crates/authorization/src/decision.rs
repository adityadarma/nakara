use std::fmt;

/// Message of a denial that has none of its own. Sent to the client.
pub const DEFAULT_DENIAL: &str = "This action is unauthorized";

/// The outcome of one authorization check.
///
/// A rule returns a `bool`, which converts to a decision, or builds one with
/// `Decision::allow`, `Decision::deny`, and `Decision::deny_with`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// `message` is `None` for `DEFAULT_DENIAL`.
    Deny {
        message: Option<String>,
    },
}

impl Decision {
    pub fn allow() -> Self {
        Self::Allow
    }

    pub fn deny() -> Self {
        Self::Deny { message: None }
    }

    /// A denial with a message for the client. It is sent as is, so it must
    /// not hold internal data.
    pub fn deny_with(message: impl Into<String>) -> Self {
        Self::Deny {
            message: Some(message.into()),
        }
    }

    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }

    pub fn is_denied(&self) -> bool {
        !self.is_allowed()
    }

    /// The message of a denial, `None` for an allow.
    pub fn message(&self) -> Option<&str> {
        match self {
            Self::Allow => None,
            Self::Deny { message } => Some(message.as_deref().unwrap_or(DEFAULT_DENIAL)),
        }
    }

    /// `Ok` for an allow, `Denied` for a denial.
    pub fn into_result(self) -> Result<(), Denied> {
        match self {
            Self::Allow => Ok(()),
            Self::Deny { message } => Err(Denied::new(message.unwrap_or(DEFAULT_DENIAL.into()))),
        }
    }
}

impl From<bool> for Decision {
    fn from(allowed: bool) -> Self {
        if allowed { Self::Allow } else { Self::deny() }
    }
}

/// A refused `authorize`. With the `authentication` feature it converts into
/// `AuthError::Forbidden`, and through it into a 403 response that carries
/// `message`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denied {
    message: String,
}

impl Denied {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Denied {}

#[cfg(test)]
#[path = "../tests/unit/decision.rs"]
mod tests;
