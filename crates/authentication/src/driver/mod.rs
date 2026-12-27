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
pub use token::{AccessTokens, Expires, IssuedToken, TokenGuard};

/// What a guard hands back after `login` or `logout`.
#[derive(Debug, Default)]
pub struct AuthTicket {
    /// Credential for the response body; `None` for cookie-based guards.
    pub token: Option<String>,
    /// Seconds until `token` expires; `None` when it never expires or the
    /// guard issues no token.
    pub expires_in: Option<u64>,
    /// CSRF token the client sends with non-GET requests.
    pub csrf: Option<String>,
    /// `Set-Cookie` values to send with the response: the session guard's
    /// remember-me cookie, or one to clear it, and those of custom guards.
    /// `apply_cookies` adds them to a response. The session middleware sets
    /// the session cookie itself.
    pub cookies: Vec<String>,
}

impl AuthTicket {
    /// Appends `cookies` to `response` as `Set-Cookie` headers. Call it on
    /// the response of a login or logout handler.
    pub fn apply_cookies(&self, response: &mut nakara_http::contract::HttpResponse) {
        for cookie in &self.cookies {
            if let Ok(value) = HeaderValue::from_str(cookie) {
                response.headers_mut().append(header::SET_COOKIE, value);
            }
        }
    }

    /// The RFC 6749 §5.1 body for a token ticket, or `None` for guards that
    /// issue no token.
    pub fn token_response(&self) -> Option<TokenResponse> {
        Some(TokenResponse {
            access_token: self.token.clone()?,
            token_type: "Bearer",
            expires_in: self.expires_in,
        })
    }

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
        if let Ok(value) = HeaderValue::from_str(&cookies.join("; "))
            && !cookies.is_empty()
        {
            headers.insert(header::COOKIE, value);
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

/// Login response body for token guards (RFC 6749 §5.1). As a response it
/// carries `Cache-Control: no-store` and `Pragma: no-cache`, as the RFC
/// requires for responses that contain a token.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub token_type: &'static str,
    /// Omitted for tokens that never expire.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
}

impl From<TokenResponse> for nakara_http::JsonResponse {
    fn from(token: TokenResponse) -> Self {
        let mut response = Self::ok(token);
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        response
    }
}

impl nakara_http::IntoResponse for TokenResponse {
    fn into_response(self) -> nakara_http::contract::HttpResponse {
        nakara_http::JsonResponse::from(self).into_response()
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
    /// asks for a long-lived credential where the driver supports one: the
    /// session guard sets a remember-me cookie (see `AuthTicket::cookies`).
    /// Token and basic guards ignore it; tokens have their own expiry.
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

    /// The challenge for a 401 on this request. Defaults to `challenge`; the
    /// token guard adds `error="invalid_token"` when the request did present
    /// a credential (RFC 6750 §3.1).
    fn challenge_for(&self, _parts: &Parts) -> Option<String> {
        self.challenge()
    }

    /// Abilities the request's credential is limited to. `None` when the
    /// credential is not limited: session and basic password logins are
    /// first-party and may do anything the user may. A token guard that finds
    /// no token returns an empty list, so a credential revoked meanwhile
    /// holds no ability.
    fn abilities<'a>(&'a self, _parts: &'a Parts) -> AuthFuture<'a, Option<Vec<String>>> {
        Box::pin(async { Ok(None) })
    }

    /// The challenge for a 403 when the credential lacks the abilities in
    /// `scope`. Only bearer-token guards send one (RFC 6750 §3.1).
    fn insufficient_scope_challenge(&self, _scope: &[String]) -> Option<String> {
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

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// CRC-32 (IEEE) of `data`. Only guards the token format against typos and
/// lets scanners recognise a token; it is not a security control.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Hex length of the secret and of the checksum in a token.
const SECRET_LEN: usize = 64;
const CHECKSUM_LEN: usize = 8;

/// `<prefix><secret><checksum>`: 64 lowercase hex characters from two random
/// UUIDs, then the CRC-32 of the secret as 8 hex characters.
pub(crate) fn make_token(prefix: &str) -> String {
    let secret = random_secret();
    let checksum = crc32(secret.as_bytes());
    format!("{prefix}{secret}{checksum:08x}")
}

/// Whether `value` has the shape `make_token(prefix)` produces, so junk is
/// rejected before any store lookup.
pub(crate) fn well_formed(prefix: &str, value: &str) -> bool {
    let Some(rest) = value.strip_prefix(prefix) else {
        return false;
    };
    if rest.len() != SECRET_LEN + CHECKSUM_LEN
        || !rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return false;
    }
    let (secret, checksum) = rest.split_at(SECRET_LEN);
    format!("{:08x}", crc32(secret.as_bytes())) == checksum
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

#[cfg(test)]
#[path = "../../tests/unit/driver/format.rs"]
mod tests;
