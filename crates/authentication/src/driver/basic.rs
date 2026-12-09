use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use nakara_http::contract::{HeaderMap, RequestParts as Parts, header};

use super::{AuthTicket, Guard};
use crate::{AuthError, AuthFuture, Authenticatable, BasicDriverConfig, UserProvider};

/// HTTP Basic authentication (RFC 7617): every request carries
/// `Authorization: Basic base64(uid:password)`, checked with
/// `UserProvider::verify_credentials`. Nothing is issued or stored, so
/// `login` and `logout` are unsupported. Each request runs the password hash,
/// so use it for internal tools or scripts, always over HTTPS.
pub struct BasicGuard<U: Authenticatable> {
    challenge: String,
    provider: Arc<dyn UserProvider<U>>,
}

impl<U: Authenticatable> BasicGuard<U> {
    /// Fails when `config` is invalid.
    pub fn new(
        config: &BasicDriverConfig,
        provider: Arc<dyn UserProvider<U>>,
    ) -> Result<Self, String> {
        Ok(Self {
            challenge: format!(
                "Basic realm=\"{}\", charset=\"UTF-8\"",
                config.resolve()?.realm
            ),
            provider,
        })
    }
}

fn credentials(parts: &Parts) -> Option<(String, String)> {
    let value = parts.headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, encoded) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = String::from_utf8(STANDARD.decode(encoded.trim()).ok()?).ok()?;
    let (uid, password) = decoded.split_once(':')?;
    Some((uid.to_owned(), password.to_owned()))
}

fn unsupported(action: &'static str) -> AuthError {
    AuthError::Unsupported {
        guard: "basic".into(),
        action,
    }
}

impl<U: Authenticatable> Guard<U> for BasicGuard<U> {
    fn driver(&self) -> &'static str {
        "basic"
    }
    fn authenticate<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<U>> {
        Box::pin(async move {
            match credentials(parts) {
                Some((uid, password)) => self.provider.verify_credentials(&uid, &password).await,
                None => Ok(None),
            }
        })
    }
    fn supports_login(&self) -> bool {
        false
    }
    fn login<'a>(
        &'a self,
        _parts: &'a Parts,
        _user: &'a U,
        _remember: bool,
    ) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async { Err(unsupported("login")) })
    }
    fn supports_logout(&self) -> bool {
        false
    }
    fn logout<'a>(&'a self, _parts: &'a Parts) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async { Err(unsupported("logout")) })
    }
    fn challenge(&self) -> Option<String> {
        Some(self.challenge.clone())
    }
    /// The guard cannot recover a user's password, so tests send the
    /// `Authorization: Basic` header themselves.
    fn authenticate_as_client<'a>(&'a self, _user: &'a U) -> AuthFuture<'a, HeaderMap> {
        Box::pin(async { Err(unsupported("authenticate_as_client")) })
    }
}
