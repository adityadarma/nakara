use std::sync::Arc;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use nakara_http::contract::{HeaderMap, HeaderValue, Method, RequestParts as Parts, header};
use nakara_session::{CSRF_HEADER, Session, SessionManager, supplied_csrf_token};

use super::{AuthTicket, Guard, digest, random_secret};
use crate::{AuthError, AuthFuture, Authenticatable, SessionDriverConfig, UserProvider};

/// Keeps the user id in the request's `nakara_session::Session` under
/// `login_<guard>`. Guards share the one
/// session, so a browser can be logged in on `web` and `admin` at once.
/// Unsafe methods (anything but GET, HEAD, OPTIONS) also need the session's
/// CSRF token in `X-CSRF-Token`; without it the request counts as a guest.
///
/// Needs the `nakara_session::start` middleware. `login` and `logout`
/// regenerate the session id and the CSRF token, so an id or token known
/// before is worthless afterwards. How long a login lasts follows the
/// session lifetime.
///
/// `login(.., remember = true)` also sets the cookie `remember_<guard>`,
/// which keeps the user logged in for `SessionDriverConfig::remember_seconds`
/// after the session ends. The cookie holds the user id and a random token;
/// the `UserProvider` stores only a hash of the token (with the user's
/// `session_version`, so changing that ends remembered logins too). One token
/// per user: remembering a new login replaces the old one. Logout removes it.
/// The cookie restores the login only on a request that would pass the CSRF
/// check anyway.
pub struct SessionGuard<U: Authenticatable> {
    guard: String,
    key: String,
    version_key: String,
    remember_cookie: String,
    remember_seconds: u64,
    sessions: Arc<SessionManager>,
    provider: Arc<dyn UserProvider<U>>,
}

impl<U: Authenticatable> SessionGuard<U> {
    /// `sessions` is the application's manager, used by
    /// `authenticate_as_client` to create sessions outside a request.
    pub fn new(
        guard: &str,
        sessions: Arc<SessionManager>,
        config: &SessionDriverConfig,
        provider: Arc<dyn UserProvider<U>>,
    ) -> Result<Self, String> {
        Ok(Self {
            guard: guard.to_owned(),
            key: format!("login_{guard}"),
            version_key: format!("login_{guard}_v"),
            remember_cookie: format!("remember_{guard}"),
            remember_seconds: config.resolve()?,
            sessions,
            provider,
        })
    }

    /// Session key holding the user id, `login_<guard>`.
    pub fn key(&self) -> &str {
        &self.key
    }

    fn remember_user(
        &self,
        session: &Session,
        user: &U,
    ) -> Result<(), nakara_session::SessionError> {
        session.put(self.key.clone(), user.auth_id())?;
        match user.session_version() {
            Some(version) => session.put(self.version_key.clone(), version),
            None => {
                session.forget(&self.version_key);
                Ok(())
            }
        }
    }

    /// What the provider stores for `token`: its hash, bound to the user's
    /// current `session_version`.
    fn proof(token: &str, user: &U) -> String {
        digest(&format!(
            "{token}:{}",
            user.session_version().unwrap_or_default()
        ))
    }

    /// The user the request's remember-me cookie stands for, if the cookie is
    /// well formed and matches the stored proof.
    async fn recall(&self, parts: &Parts, session: &Session) -> Result<Option<U>, AuthError> {
        if !self.provider.supports_remember() {
            return Ok(None);
        }
        let Some(cookie) = cookie_value(parts, &self.remember_cookie) else {
            return Ok(None);
        };
        if !is_safe(parts) && !session.verify_token(supplied_token(parts).as_deref()) {
            return Ok(None);
        }
        let Some((id, token)) = cookie
            .split_once('.')
            .and_then(|(id, token)| Some((decode_id::<U::Id>(id)?, token)))
        else {
            return Ok(None);
        };
        let Some(user) = self.provider.find_by_id(id.clone()).await? else {
            return Ok(None);
        };
        let Some(stored) = self.provider.remember_token(id).await? else {
            return Ok(None);
        };
        if !same(&stored, &Self::proof(token, &user)) {
            return Ok(None);
        }
        session.regenerate();
        session.restart_lifetime();
        self.remember_user(session, &user)
            .map_err(|error| AuthError::Internal(error.to_string()))?;
        Ok(Some(user))
    }

    /// Stores a new remember-me token for `user` and returns its cookie.
    async fn remember(&self, user: &U) -> Result<String, AuthError> {
        let id = user.auth_id();
        let token = random_secret();
        let json =
            serde_json::to_vec(&id).map_err(|error| AuthError::Internal(error.to_string()))?;
        self.provider
            .set_remember_token(id, Some(Self::proof(&token, user)))
            .await?;
        let value = format!("{}.{token}", URL_SAFE_NO_PAD.encode(json));
        Ok(self
            .sessions
            .cookie_with(&self.remember_cookie, &value, self.remember_seconds))
    }
}

fn is_safe(parts: &Parts) -> bool {
    matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn decode_id<I: serde::de::DeserializeOwned>(value: &str) -> Option<I> {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(value).ok()?).ok()
}

/// Value of cookie `name` in the request's `Cookie` headers.
fn cookie_value<'a>(parts: &'a Parts, name: &str) -> Option<&'a str> {
    parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|item| item.trim().strip_prefix(name)?.strip_prefix('='))
        .filter(|value| !value.is_empty())
}

/// Compares in time that does not depend on where the values differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |diff, (x, y)| diff | (x ^ y))
            == 0
}

fn session(parts: &Parts) -> Result<&Session, AuthError> {
    parts.extensions.get::<Session>().ok_or_else(|| {
        AuthError::Internal(
            "session guard: no session on this request; add the nakara::session::start middleware"
                .into(),
        )
    })
}

/// The request's CSRF token from the header or, in handlers, a form field.
fn supplied_token(parts: &Parts) -> Option<String> {
    let body = parts.extensions.get::<nakara_http::contract::Body>();
    supplied_csrf_token(&parts.headers, body.map(|body| &body[..]))
}

impl<U: Authenticatable> Guard<U> for SessionGuard<U> {
    fn driver(&self) -> &'static str {
        "session"
    }

    fn authenticate<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<U>> {
        Box::pin(async move {
            let session = session(parts)?;
            let Some(id) = session.get::<U::Id>(&self.key) else {
                return self.recall(parts, session).await;
            };
            if !is_safe(parts) && !session.verify_token(supplied_token(parts).as_deref()) {
                return Ok(None);
            }
            let Some(user) = self.provider.find_by_id(id).await? else {
                return Ok(None);
            };
            // A changed `session_version` ends every session of the user.
            let stored = session.get::<String>(&self.version_key);
            Ok((stored == user.session_version()).then_some(user))
        })
    }

    fn validate_login_request<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, ()> {
        Box::pin(async move {
            let session = session(parts)?;
            if !session.verify_token(supplied_token(parts).as_deref()) {
                return Err(AuthError::CsrfMismatch);
            }
            Ok(())
        })
    }

    fn login<'a>(
        &'a self,
        parts: &'a Parts,
        user: &'a U,
        remember: bool,
    ) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let session = session(parts)?;
            if remember && !self.provider.supports_remember() {
                return Err(AuthError::Unsupported {
                    guard: self.guard.clone(),
                    action: "remember",
                });
            }
            session.regenerate();
            session.restart_lifetime();
            self.remember_user(session, user)
                .map_err(|error| AuthError::Internal(error.to_string()))?;
            let mut ticket = AuthTicket {
                csrf: Some(session.regenerate_token()),
                ..AuthTicket::default()
            };
            if remember {
                ticket.cookies.push(self.remember(user).await?);
            }
            Ok(ticket)
        })
    }

    /// Removes this guard's user from the session and regenerates the id
    /// and CSRF token; other guards and session values stay. With a
    /// server-side driver the old id is destroyed, so a copied cookie stops
    /// working; with the cookie driver it stays valid until it expires. The
    /// user's remember-me token is deleted and its cookie cleared, so a
    /// remembered login on other browsers ends as well.
    fn logout<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let session = session(parts)?;
            let id = session.get::<U::Id>(&self.key);
            session.forget(&self.key);
            session.forget(&self.version_key);
            session.regenerate();
            session.regenerate_token();
            let mut ticket = AuthTicket::default();
            if self.provider.supports_remember() {
                if let Some(id) = id {
                    self.provider.set_remember_token(id, None).await?;
                }
                if cookie_value(parts, &self.remember_cookie).is_some() {
                    ticket
                        .cookies
                        .push(self.sessions.cookie_with(&self.remember_cookie, "", 0));
                }
            }
            Ok(ticket)
        })
    }

    /// Creates and saves a session for `user` outside any request.
    fn authenticate_as_client<'a>(&'a self, user: &'a U) -> AuthFuture<'a, HeaderMap> {
        Box::pin(async move {
            let internal =
                |error: nakara_session::SessionError| AuthError::Internal(error.to_string());
            let session = self.sessions.load(None).await.map_err(internal)?;
            self.remember_user(&session, user).map_err(internal)?;
            let csrf = session.token();
            let set_cookie = self
                .sessions
                .save(&session)
                .await
                .map_err(internal)?
                .ok_or("session guard: the session was not saved")?;
            let pair = set_cookie.split(';').next().unwrap_or_default();
            let mut headers = HeaderMap::new();
            headers.insert(
                header::COOKIE,
                HeaderValue::from_str(pair).map_err(|e| AuthError::Internal(e.to_string()))?,
            );
            headers.insert(
                CSRF_HEADER,
                HeaderValue::from_str(&csrf).map_err(|e| AuthError::Internal(e.to_string()))?,
            );
            Ok(headers)
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/session.rs"]
mod tests;
