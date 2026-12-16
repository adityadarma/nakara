use std::sync::Arc;

use nakara_http::contract::{HeaderMap, HeaderValue, Method, RequestParts as Parts, header};
use nakara_session::{CSRF_HEADER, Session, SessionManager, supplied_csrf_token};

use super::{AuthTicket, Guard};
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
/// session lifetime; `remember` is not supported yet.
pub struct SessionGuard<U: Authenticatable> {
    key: String,
    version_key: String,
    sessions: Arc<SessionManager>,
    provider: Arc<dyn UserProvider<U>>,
}

impl<U: Authenticatable> SessionGuard<U> {
    /// `sessions` is the application's manager, used by
    /// `authenticate_as_client` to create sessions outside a request.
    pub fn new(
        guard: &str,
        sessions: Arc<SessionManager>,
        _config: &SessionDriverConfig,
        provider: Arc<dyn UserProvider<U>>,
    ) -> Result<Self, String> {
        Ok(Self {
            key: format!("login_{guard}"),
            version_key: format!("login_{guard}_v"),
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
                return Ok(None);
            };
            if !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS)
                && !session.verify_token(supplied_token(parts).as_deref())
            {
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
        _remember: bool,
    ) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let session = session(parts)?;
            session.regenerate();
            session.restart_lifetime();
            self.remember_user(session, user)
                .map_err(|error| AuthError::Internal(error.to_string()))?;
            Ok(AuthTicket {
                csrf: Some(session.regenerate_token()),
                ..AuthTicket::default()
            })
        })
    }

    /// Removes this guard's user from the session and regenerates the id
    /// and CSRF token; other guards and session values stay. With a
    /// server-side driver the old id is destroyed, so a copied cookie stops
    /// working; with the cookie driver it stays valid until it expires.
    fn logout<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let session = session(parts)?;
            session.forget(&self.key);
            session.forget(&self.version_key);
            session.regenerate();
            session.regenerate_token();
            Ok(AuthTicket::default())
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
