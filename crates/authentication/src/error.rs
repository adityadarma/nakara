use std::{fmt, future::Future, pin::Pin};

use nakara_http::{
    HttpError, IntoResponse,
    contract::{HeaderMap, HeaderValue, HttpResponse, header},
};
/// Future returned by `Guard` and `UserProvider` methods.
pub type AuthFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AuthError>> + Send + 'a>>;

/// Authentication failures. Each converts into an HTTP response.
pub enum AuthError {
    /// 401: the request has no valid credential for `guard`. `challenge`
    /// becomes the `WWW-Authenticate` header (basic auth).
    Unauthorized {
        guard: String,
        challenge: Option<String>,
    },
    /// 401: uid and password do not match.
    InvalidCredentials,
    /// 403: a state-changing session-auth request has no matching CSRF token.
    CsrfMismatch,
    /// 403: the credential of `guard` lacks the abilities in `scope`.
    /// `challenge` becomes `WWW-Authenticate: Bearer error="insufficient_scope"`.
    InsufficientScope {
        guard: String,
        scope: Vec<String>,
        challenge: Option<String>,
    },
    /// 403: an authorization check (`nakara-authorization`) refused the
    /// action. `message` is sent to the client, so it must not hold internal
    /// data.
    Forbidden { message: String },
    /// 429: too many failed logins. `retry_after` is in seconds.
    TooManyAttempts { retry_after: u64 },
    /// 400: no guard with this name is configured.
    UnknownGuard(String),
    /// 400: the guard's driver cannot perform `action`, for example `logout` on basic.
    Unsupported { guard: String, action: &'static str },
    /// 500: storage or signing failure. The message is logged, not sent.
    Internal(String),
}

impl AuthError {
    /// Stable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized { .. } => "E_UNAUTHORIZED_ACCESS",
            Self::InvalidCredentials => "E_INVALID_CREDENTIALS",
            Self::CsrfMismatch => "E_CSRF_TOKEN_MISMATCH",
            Self::InsufficientScope { .. } => "E_INSUFFICIENT_SCOPE",
            Self::Forbidden { .. } => "E_AUTHORIZATION_FAILURE",
            Self::TooManyAttempts { .. } => "E_TOO_MANY_ATTEMPTS",
            Self::UnknownGuard(_) => "E_UNKNOWN_GUARD",
            Self::Unsupported { .. } => "E_UNSUPPORTED_ACTION",
            Self::Internal(_) => "E_AUTH_INTERNAL",
        }
    }
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized { guard, .. } => write!(f, "unauthorized for guard `{guard}`"),
            Self::InvalidCredentials => f.write_str("invalid credentials"),
            Self::CsrfMismatch => f.write_str("CSRF token mismatch"),
            Self::InsufficientScope { guard, scope, .. } => write!(
                f,
                "guard `{guard}` credential lacks the abilities: {}",
                scope.join(" ")
            ),
            Self::Forbidden { message } => write!(f, "forbidden: {message}"),
            Self::TooManyAttempts { retry_after } => {
                write!(f, "too many attempts, retry in {retry_after} seconds")
            }
            Self::UnknownGuard(guard) => write!(f, "unknown guard `{guard}`"),
            Self::Unsupported { guard, action } => {
                write!(f, "guard `{guard}` does not support {action}")
            }
            Self::Internal(message) => write!(
                f,
                "authentication failed: {}",
                nakara_core::telemetry::redact_text(message)
            ),
        }
    }
}

impl fmt::Debug for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthError")
            .field("code", &self.code())
            .field("message", &self.to_string())
            .finish()
    }
}

impl std::error::Error for AuthError {}

impl From<String> for AuthError {
    fn from(message: String) -> Self {
        Self::Internal(message)
    }
}

impl From<&str> for AuthError {
    fn from(message: &str) -> Self {
        Self::Internal(message.to_owned())
    }
}

/// The error with the headers its response needs: `WWW-Authenticate` when the
/// guard sends a challenge and `Retry-After` when throttled.
impl From<AuthError> for HttpError {
    fn from(error: AuthError) -> Self {
        let mut headers = HeaderMap::new();
        let challenge = match &error {
            AuthError::Unauthorized { challenge, .. }
            | AuthError::InsufficientScope { challenge, .. } => challenge.as_deref(),
            _ => None,
        };
        if let Some(value) = challenge.and_then(|value| HeaderValue::from_str(value).ok()) {
            headers.insert(header::WWW_AUTHENTICATE, value);
        }
        if let AuthError::TooManyAttempts { retry_after } = &error {
            headers.insert(header::RETRY_AFTER, HeaderValue::from(*retry_after));
        }
        match error {
            AuthError::Unauthorized { .. } => Self::Unauthorized("unauthorized".into()),
            AuthError::InvalidCredentials => Self::Unauthorized("invalid credentials".into()),
            AuthError::CsrfMismatch => Self::Forbidden("CSRF token mismatch".into()),
            AuthError::InsufficientScope { .. } => Self::Forbidden("insufficient scope".into()),
            AuthError::Forbidden { message } => Self::Forbidden(message),
            AuthError::TooManyAttempts { .. } => Self::TooManyRequests("too many attempts".into()),
            AuthError::UnknownGuard(_) => Self::BadRequest("unknown guard".into()),
            error @ AuthError::Unsupported { .. } => Self::BadRequest(error.to_string()),
            AuthError::Internal(message) => Self::Internal(message),
        }
        .with_headers(headers)
    }
}

/// The `HttpError` response for this failure, headers included.
impl IntoResponse for AuthError {
    fn into_response(self) -> HttpResponse {
        HttpError::from(self).into_response()
    }
}

#[cfg(test)]
#[path = "../tests/unit/error.rs"]
mod tests;
