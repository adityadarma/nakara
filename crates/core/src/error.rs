use std::fmt::{Display, Formatter};

#[derive(Debug)]
pub enum FrameworkError {
    Configuration(String),
    Startup(String),
}
impl Display for FrameworkError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Configuration(s) => write!(f, "configuration error: {s}"),
            Self::Startup(s) => write!(f, "startup error: {s}"),
        }
    }
}
impl std::error::Error for FrameworkError {}
pub type Result<T> = std::result::Result<T, FrameworkError>;

/// Consistent lookup failure for a named connection/store/service manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamedResourceError {
    NotDefined {
        resource: &'static str,
        name: String,
    },
    Unavailable {
        resource: &'static str,
        name: String,
        reason: String,
    },
}

impl NamedResourceError {
    pub fn not_defined(resource: &'static str, name: impl Into<String>) -> Self {
        Self::NotDefined {
            resource,
            name: name.into(),
        }
    }

    pub fn unavailable(
        resource: &'static str,
        name: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self::Unavailable {
            resource,
            name: name.into(),
            reason: reason.into(),
        }
    }

    pub fn resource(&self) -> &'static str {
        match self {
            Self::NotDefined { resource, .. } | Self::Unavailable { resource, .. } => resource,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::NotDefined { name, .. } | Self::Unavailable { name, .. } => name,
        }
    }
}

impl Display for NamedResourceError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotDefined { resource, name } => {
                write!(f, "{resource} `{name}` is not defined")
            }
            Self::Unavailable {
                resource,
                name,
                reason,
            } => write!(f, "{resource} `{name}` is not available: {reason}"),
        }
    }
}

impl std::error::Error for NamedResourceError {}

impl From<NamedResourceError> for FrameworkError {
    fn from(error: NamedResourceError) -> Self {
        Self::Configuration(error.to_string())
    }
}
