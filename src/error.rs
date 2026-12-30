//! `AppError`, the error of a service. A service returns
//! `Result<T, AppError>`, and `?` in a controller turns it into an
//! `HttpError`, so the framework answers it (see "Error Responses" in the
//! docs). The service itself does not name a status or a response.
//!
//! ```ignore
//! use nakara::error::AppError;
//!
//! pub async fn open(me: &User, id: i64) -> Result<Outlet, AppError> {
//!     let outlet = Outlet::find_in(me.tenant_id, id)
//!         .await
//!         .map_err(|error| AppError::not_found_or(error, "outlet not found"))?;
//!     if !me.may_see_outlet(outlet.id) {
//!         return Err(AppError::forbidden("this outlet is not yours"));
//!     }
//!     Ok(outlet)
//! }
//! ```
//!
//! The enum is `#[non_exhaustive]`: `Database` exists with `database-http`
//! and `Auth` with `authentication`, so a `match` needs a `_` arm.

use std::fmt;

#[cfg(feature = "authentication")]
use crate::authentication::AuthError;
#[cfg(feature = "database-http")]
use crate::database::DatabaseError;
use crate::http::HttpError;

#[non_exhaustive]
pub enum AppError {
    /// 404. The message is sent to the client.
    NotFound(String),
    /// 403. The message is sent to the client.
    Forbidden(String),
    /// 409, for example a rule the user broke. The message is sent to the
    /// client.
    Conflict(String),
    /// 500. The message is logged, redacted, and never sent.
    Internal(String),
    /// With `database-http`. A missing record is 404, a unique or foreign-key
    /// violation is 409, and anything else is a 500 that hides the cause.
    #[cfg(feature = "database-http")]
    Database(DatabaseError),
    /// With `authentication`. 401, 403 or 429, by the kind of failure.
    #[cfg(feature = "authentication")]
    Auth(AuthError),
}

impl AppError {
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::Forbidden(message.into())
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }

    /// An unexpected failure. The cause goes to the log and never to the
    /// client.
    pub fn internal(error: impl fmt::Display) -> Self {
        Self::Internal(error.to_string())
    }

    /// A missing record becomes `NotFound(message)`. Any other database
    /// failure stays a database error, so a broken connection is not a 404.
    #[cfg(feature = "database-http")]
    pub fn not_found_or(error: DatabaseError, message: impl Into<String>) -> Self {
        match error {
            DatabaseError::NotFound(_) => Self::not_found(message),
            other => Self::Database(other),
        }
    }
}

#[cfg(feature = "database-http")]
impl From<DatabaseError> for AppError {
    fn from(error: DatabaseError) -> Self {
        Self::Database(error)
    }
}

#[cfg(feature = "authentication")]
impl From<AuthError> for AppError {
    fn from(error: AuthError) -> Self {
        Self::Auth(error)
    }
}

impl From<AppError> for HttpError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::NotFound(message) => HttpError::not_found(message),
            AppError::Forbidden(message) => HttpError::forbidden(message),
            AppError::Conflict(message) => HttpError::conflict(message),
            AppError::Internal(message) => HttpError::internal(message),
            #[cfg(feature = "database-http")]
            AppError::Database(error) => error.into(),
            #[cfg(feature = "authentication")]
            AppError::Auth(error) => error.into(),
        }
    }
}

impl fmt::Debug for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(message) => f.debug_tuple("NotFound").field(message).finish(),
            Self::Forbidden(message) => f.debug_tuple("Forbidden").field(message).finish(),
            Self::Conflict(message) => f.debug_tuple("Conflict").field(message).finish(),
            Self::Internal(message) => f
                .debug_tuple("Internal")
                .field(&crate::core::telemetry::redact_text(message).to_string())
                .finish(),
            #[cfg(feature = "database-http")]
            Self::Database(error) => f.debug_tuple("Database").field(error).finish(),
            #[cfg(feature = "authentication")]
            Self::Auth(error) => f.debug_tuple("Auth").field(error).finish(),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(message) | Self::Forbidden(message) | Self::Conflict(message) => {
                f.write_str(message)
            }
            Self::Internal(message) => {
                write!(
                    f,
                    "internal error: {}",
                    crate::core::telemetry::redact_text(message)
                )
            }
            #[cfg(feature = "database-http")]
            Self::Database(error) => write!(f, "{error}"),
            #[cfg(feature = "authentication")]
            Self::Auth(error) => write!(f, "{error:?}"),
        }
    }
}

impl std::error::Error for AppError {}

#[cfg(test)]
#[path = "../tests/unit/error.rs"]
mod tests;
