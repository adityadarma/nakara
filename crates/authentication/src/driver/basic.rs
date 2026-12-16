use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use nakara_http::contract::{HeaderMap, RequestParts as Parts, header};

use super::{AuthTicket, Guard};
use crate::{
    AccessTokens, AuthError, AuthFuture, Authenticatable, BasicDriverConfig, ClientAddress,
    Throttler, UserProvider,
};

/// HTTP Basic authentication (RFC 7617): every request carries
/// `Authorization: Basic base64(uid:password)`, checked with
/// `UserProvider::verify_credentials`. Nothing is issued or stored, so
/// `login` and `logout` are unsupported. Each request runs the password hash,
/// so use it for internal tools or scripts, always over HTTPS (the
/// credentials are only base64, not encrypted; terminate TLS at the proxy
/// and send HSTS).
///
/// Failed checks count towards login throttling (`AuthConfig::throttle`).
/// With `BasicDriverConfig::token_guard`, a password that has the format of
/// an access token of that guard is authenticated as that token instead,
/// without running the password hash.
pub struct BasicGuard<U: Authenticatable> {
    name: String,
    challenge: String,
    provider: Arc<dyn UserProvider<U>>,
    tokens: Option<AccessTokens<U::Id>>,
    throttler: Option<Arc<Throttler>>,
}

impl<U: Authenticatable> BasicGuard<U> {
    /// `name` is the guard's name, part of the throttling keys. `tokens` are
    /// the access tokens accepted as passwords. Fails when `config` is
    /// invalid.
    pub fn new(
        name: &str,
        config: &BasicDriverConfig,
        provider: Arc<dyn UserProvider<U>>,
        tokens: Option<AccessTokens<U::Id>>,
        throttler: Option<Arc<Throttler>>,
    ) -> Result<Self, String> {
        Ok(Self {
            name: name.to_owned(),
            challenge: format!(
                "Basic realm=\"{}\", charset=\"UTF-8\"",
                config.resolve()?.realm
            ),
            provider,
            tokens,
            throttler,
        })
    }
}

/// The user name and password of the request's `Authorization: Basic` header.
pub(crate) fn credentials(parts: &Parts) -> Option<(String, String)> {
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
            let Some((uid, password)) = credentials(parts) else {
                return Ok(None);
            };
            if let Some(tokens) = &self.tokens
                && tokens.looks_like_token(&password)
            {
                let Some(token) = tokens.find(&password).await? else {
                    return Ok(None);
                };
                let Some(user) = self.provider.find_by_id(token.user_id.clone()).await? else {
                    return Ok(None);
                };
                tokens.touch(&token).await?;
                return Ok(Some(user));
            }
            let client = parts.extensions.get::<ClientAddress>();
            if let Some(throttler) = &self.throttler {
                throttler.ensure(&self.name, &uid, client).await?;
            }
            let user = self.provider.verify_credentials(&uid, &password).await?;
            if let Some(throttler) = &self.throttler {
                match &user {
                    Some(_) => throttler.succeeded(&self.name, &uid, client).await?,
                    None => throttler.failed(&self.name, &uid, client).await?,
                }
            }
            Ok(user)
        })
    }
    fn abilities<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<Vec<String>>> {
        Box::pin(async move {
            let (Some(tokens), Some((_, password))) = (&self.tokens, credentials(parts)) else {
                return Ok(None);
            };
            if !tokens.looks_like_token(&password) {
                return Ok(None);
            }
            let token = tokens.find(&password).await?;
            Ok(Some(token.map(|token| token.abilities).unwrap_or_default()))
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
