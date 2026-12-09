pub mod basic;
#[cfg(feature = "session")]
pub mod session;
pub mod token;

use std::time::{SystemTime, UNIX_EPOCH};

use nakara_http::contract::{HeaderMap, HeaderValue, RequestParts as Parts, header};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{AuthFuture, Authenticatable};

pub use basic::BasicGuard;
#[cfg(feature = "session")]
pub use session::SessionGuard;
pub use token::TokenGuard;

/// What a guard hands back after `login` or `logout`.
#[derive(Debug, Default)]
pub struct AuthTicket {
    /// Credential for the response body; `None` for cookie-based guards.
    pub token: Option<String>,
    /// CSRF token the client sends with non-GET requests.
    pub csrf: Option<String>,
    /// `Set-Cookie` values to send with the response, for custom guards.
    /// The session guard sends none: the session middleware sets its cookie.
    pub cookies: Vec<String>,
}

impl AuthTicket {
    /// Request headers that present this ticket: `Authorization: Bearer`,
    /// `Cookie`, and `X-CSRF-Token`. Used by `Guard::authenticate_as_client`.
    pub fn client_headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(value) = self
            .token
            .as_ref()
            .and_then(|token| HeaderValue::from_str(&format!("Bearer {token}")).ok())
        {
            headers.insert(header::AUTHORIZATION, value);
        }
        let cookies: Vec<&str> = self
            .cookies
            .iter()
            .filter_map(|cookie| cookie.split(';').next())
            .filter(|pair| !pair.ends_with('='))
            .collect();
        if let Ok(value) = HeaderValue::from_str(&cookies.join("; ")) {
            if !cookies.is_empty() {
                headers.insert(header::COOKIE, value);
            }
        }
        if let Some(value) = self
            .csrf
            .as_ref()
            .and_then(|csrf| HeaderValue::from_str(csrf).ok())
        {
            headers.insert("x-csrf-token", value);
        }
        headers
    }
}

/// One way of proving who sent a request. One instance serves every
/// request of its guard name; per-request state (the cached user) lives in
/// `Auth`. Built-in drivers are `token`, `session`, and `basic`; add
/// others with `AuthManagerBuilder::extend`.
///
/// Application code normally calls `Auth`, which adds caching, events, and
/// the `supports_*` checks around these methods.
pub trait Guard<U: Authenticatable>: Send + Sync {
    /// Driver name, for example `session`.
    fn driver(&self) -> &'static str;

    /// The user behind the request's credential. `Ok(None)` when the request
    /// carries no valid credential for this guard; `Err` only for failures
    /// such as an unavailable database.
    fn authenticate<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<U>>;

    /// Whether `login` can issue a credential. `false` for basic auth.
    fn supports_login(&self) -> bool {
        true
    }

    /// Validates ambient request state before credentials are checked or a
    /// user is created/logged in. Stateless guards accept every request;
    /// the session guard requires the guest/authenticated session's CSRF
    /// token, protecting the first browser login/form POST too.
    fn validate_login_request<'a>(&'a self, _parts: &'a Parts) -> AuthFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    /// Issues a credential for `user` on the request in `parts`. `remember`
    /// asks for a long-lived credential where the driver supports one; no
    /// built-in driver does yet.
    fn login<'a>(
        &'a self,
        parts: &'a Parts,
        user: &'a U,
        remember: bool,
    ) -> AuthFuture<'a, AuthTicket>;

    /// Whether `logout` is available. `false` for basic auth. A session
    /// guard on the cookie session driver supports logout, but a copied
    /// cookie stays valid until it expires.
    fn supports_logout(&self) -> bool {
        true
    }

    /// Revokes the request's credential. The ticket carries cookies to clear.
    fn logout<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, AuthTicket>;

    /// `WWW-Authenticate` value sent with 401 responses, if any.
    fn challenge(&self) -> Option<String> {
        None
    }

    /// Request headers that authenticate as `user`, for tests. Defaults to
    /// the headers of a `login` on an empty request.
    fn authenticate_as_client<'a>(&'a self, user: &'a U) -> AuthFuture<'a, HeaderMap> {
        Box::pin(async move {
            let (parts, ()) = http::Request::new(()).into_parts();
            Ok(self.login(&parts, user, false).await?.client_headers())
        })
    }
}

pub(crate) fn bearer(parts: &Parts) -> Option<&str> {
    parts
        .headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .filter(|s| !s.is_empty())
}

pub(crate) fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

pub(crate) fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(crate) fn expires_at(ttl_seconds: u64) -> i64 {
    now().saturating_add(i64::try_from(ttl_seconds).unwrap_or(i64::MAX))
}
