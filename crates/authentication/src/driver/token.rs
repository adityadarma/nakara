use std::sync::Arc;

use nakara_http::contract::RequestParts as Parts;

use super::{AuthTicket, Guard, bearer, digest, expires_at, make_token, now, well_formed};
use crate::{
    AccessToken, AuthError, AuthFuture, Authenticatable, CredentialStore, NewAccessToken,
    TokenDriverConfig, TokenExpiry, UserProvider,
};

/// How often a token's last-used time is written, in seconds.
const TOUCH_INTERVAL: i64 = 60;

/// A token just issued. `token` is the only time the plain value exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedToken {
    /// The id the store gave the token; empty when it gives none.
    pub id: String,
    pub token: String,
    /// Unix seconds; `None` for a token that never expires.
    pub expires_at: Option<i64>,
}

impl IssuedToken {
    /// Seconds until the token expires; `None` when it never does.
    pub fn expires_in(&self) -> Option<u64> {
        self.expires_at
            .map(|at| u64::try_from(at.saturating_sub(now())).unwrap_or(0))
    }
}

/// When a token issued by `AccessTokens::issue` expires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expires {
    /// The driver's `expiry` setting.
    Default,
    /// Unix seconds.
    At(i64),
    /// Until revoked, whatever the driver's `expiry` says.
    Never,
}

/// Issues, reads, lists, and revokes the access tokens of one `token` guard.
/// Get it from `AuthManager::tokens` or `Auth::tokens`.
pub struct AccessTokens<I: Clone + Send + Sync + 'static> {
    kind: String,
    store: Arc<dyn CredentialStore<I>>,
    prefix: String,
    expiry: TokenExpiry,
}

impl<I: Clone + Send + Sync + 'static> Clone for AccessTokens<I> {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind.clone(),
            store: self.store.clone(),
            prefix: self.prefix.clone(),
            expiry: self.expiry,
        }
    }
}

impl<I: Clone + Send + Sync + 'static> AccessTokens<I> {
    /// Fails when `config` is invalid or `kind` is not a valid guard name.
    pub fn new(
        kind: impl Into<String>,
        store: Arc<dyn CredentialStore<I>>,
        config: &TokenDriverConfig,
    ) -> Result<Self, String> {
        let kind = kind.into();
        if !crate::config::is_name(&kind) {
            return Err(format!(
                "guard name `{kind}` must be 1-16 characters of a-z, 0-9, or _"
            ));
        }
        let config = config.resolve()?;
        Ok(Self {
            kind,
            store,
            prefix: config.prefix,
            expiry: config.expiry,
        })
    }

    /// Whether `value` has the shape of a token of this guard (prefix, length,
    /// characters, and checksum). No store is asked.
    pub fn looks_like_token(&self, value: &str) -> bool {
        well_formed(&self.prefix, value)
    }

    /// Creates a token for `user_id`. Fails when `name` is empty or longer
    /// than 255 bytes, or when the store cannot keep abilities and `abilities`
    /// is not `["*"]`.
    pub async fn issue(
        &self,
        user_id: I,
        name: &str,
        abilities: &[&str],
        expires: Expires,
    ) -> Result<IssuedToken, AuthError> {
        if name.is_empty() || name.len() > 255 {
            return Err("token name must be 1-255 bytes".into());
        }
        let abilities: Vec<String> = abilities
            .iter()
            .map(|ability| (*ability).to_owned())
            .collect();
        let expires_at = match expires {
            Expires::At(at) => Some(at),
            Expires::Never => None,
            Expires::Default => match self.expiry {
                TokenExpiry::After(seconds) => Some(expires_at(seconds)),
                TokenExpiry::Never => None,
            },
        };
        let token = make_token(&self.prefix);
        let id = self
            .store
            .create_token(NewAccessToken {
                hash: &digest(&token),
                user_id,
                kind: &self.kind,
                name,
                abilities: &abilities,
                expires_at,
            })
            .await?;
        Ok(IssuedToken {
            id,
            token,
            expires_at,
        })
    }

    /// The live token with this plain value. `None` for a value that is
    /// malformed, unknown, expired, or revoked; a malformed value costs no
    /// store query. The store filters expired tokens; this checks
    /// `expires_at` again, so a store that forgets cannot accept one.
    pub async fn find(&self, token: &str) -> Result<Option<AccessToken<I>>, AuthError> {
        if !self.looks_like_token(token) {
            return Ok(None);
        }
        let found = self.store.find_token(&digest(token), &self.kind).await?;
        Ok(found.filter(|token| token.expires_at.is_none_or(|at| at > now())))
    }

    /// The token the request's `Authorization: Bearer` header presents, for
    /// reading its name and abilities in a handler.
    pub async fn current(&self, parts: &Parts) -> Result<Option<AccessToken<I>>, AuthError> {
        match bearer(parts) {
            Some(value) => self.find(value).await,
            None => Ok(None),
        }
    }

    /// Records the use of `token`, at most once a minute.
    pub(crate) async fn touch(&self, token: &AccessToken<I>) -> Result<(), AuthError> {
        let at = now();
        if token
            .last_used_at
            .is_none_or(|last| at.saturating_sub(last) >= TOUCH_INTERVAL)
        {
            self.store.touch(&token.id, at).await?;
        }
        Ok(())
    }

    /// The live tokens of `user_id`, newest first.
    pub async fn list(&self, user_id: I) -> Result<Vec<AccessToken<I>>, AuthError> {
        Ok(self.store.list(user_id, &self.kind).await?)
    }

    /// Revokes token `id` of `user_id`. `false` when the user has no such token.
    pub async fn revoke(&self, user_id: I, id: &str) -> Result<bool, AuthError> {
        Ok(self.store.revoke_by_id(user_id, &self.kind, id).await?)
    }

    /// Revokes every token of `user_id` on this guard, except token
    /// `except_id` (usually the current one, so the caller stays logged in).
    /// Returns how many were removed. Use it after a password change.
    pub async fn revoke_all(
        &self,
        user_id: I,
        except_id: Option<&str>,
    ) -> Result<u64, AuthError> {
        Ok(self
            .store
            .revoke_all(user_id, &self.kind, except_id)
            .await?)
    }
}

/// Opaque bearer tokens (RFC 6750): `<prefix><secret><checksum>`. Only
/// SHA-256 hashes are stored, tagged with the guard name, so tokens from one
/// guard are rejected by another. `login` issues a token named `login` with
/// every ability; `AccessTokens::issue` makes named tokens with chosen
/// abilities. Responses to unauthenticated requests carry
/// `WWW-Authenticate: Bearer`.
pub struct TokenGuard<U: Authenticatable> {
    tokens: AccessTokens<U::Id>,
    provider: Arc<dyn UserProvider<U>>,
    realm: String,
}

impl<U: Authenticatable> TokenGuard<U> {
    /// Fails when `config` is invalid.
    pub fn new(
        kind: impl Into<String>,
        store: Arc<dyn CredentialStore<U::Id>>,
        config: &TokenDriverConfig,
        provider: Arc<dyn UserProvider<U>>,
    ) -> Result<Self, String> {
        Ok(Self {
            tokens: AccessTokens::new(kind, store, config)?,
            provider,
            realm: config.resolve()?.realm,
        })
    }

    fn bearer_challenge(&self) -> String {
        format!("Bearer realm=\"{}\"", self.realm)
    }
}

impl<U: Authenticatable> Guard<U> for TokenGuard<U> {
    fn driver(&self) -> &'static str {
        "token"
    }
    fn authenticate<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<U>> {
        Box::pin(async move {
            let Some(token) = self.tokens.current(parts).await? else {
                return Ok(None);
            };
            let Some(user) = self.provider.find_by_id(token.user_id.clone()).await? else {
                return Ok(None);
            };
            self.tokens.touch(&token).await?;
            Ok(Some(user))
        })
    }
    fn login<'a>(
        &'a self,
        _parts: &'a Parts,
        user: &'a U,
        _remember: bool,
    ) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let issued = self
                .tokens
                .issue(user.auth_id(), "login", &["*"], Expires::Default)
                .await?;
            Ok(AuthTicket {
                expires_in: issued.expires_in(),
                token: Some(issued.token),
                ..AuthTicket::default()
            })
        })
    }
    fn logout<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let value = bearer(parts).ok_or("missing token")?;
            self.tokens
                .store
                .revoke(&digest(value), &self.tokens.kind)
                .await?;
            Ok(AuthTicket::default())
        })
    }
    fn abilities<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<Vec<String>>> {
        Box::pin(async move {
            let token = self.tokens.current(parts).await?;
            Ok(Some(token.map(|token| token.abilities).unwrap_or_default()))
        })
    }
    fn challenge(&self) -> Option<String> {
        Some(self.bearer_challenge())
    }
    fn challenge_for(&self, parts: &Parts) -> Option<String> {
        let challenge = self.bearer_challenge();
        Some(if bearer(parts).is_some() {
            format!("{challenge}, error=\"invalid_token\"")
        } else {
            challenge
        })
    }
    fn insufficient_scope_challenge(&self, scope: &[String]) -> Option<String> {
        let scope: Vec<String> = scope
            .iter()
            .map(|name| name.chars().filter(|c| !matches!(c, '"' | '\\')).collect())
            .collect();
        Some(format!(
            "{}, error=\"insufficient_scope\", scope=\"{}\"",
            self.bearer_challenge(),
            scope.join(" ")
        ))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/driver/token.rs"]
mod tests;
