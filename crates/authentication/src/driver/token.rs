use std::sync::Arc;

use nakara_http::contract::RequestParts as Parts;

use super::{AuthTicket, Guard, bearer, digest, expires_at, random_secret};
use crate::{AuthFuture, Authenticatable, CredentialStore, TokenDriverConfig, UserProvider};

/// Opaque bearer tokens. Only SHA-256 hashes are stored, tagged with the
/// guard name, so tokens from one guard are rejected by another.
pub struct TokenGuard<U: Authenticatable> {
    kind: String,
    store: Arc<dyn CredentialStore<U::Id>>,
    ttl_seconds: u64,
    provider: Arc<dyn UserProvider<U>>,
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
            kind: kind.into(),
            store,
            ttl_seconds: config.resolve()?.ttl_seconds,
            provider,
        })
    }
}

impl<U: Authenticatable> Guard<U> for TokenGuard<U> {
    fn driver(&self) -> &'static str {
        "token"
    }
    fn authenticate<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<U>> {
        Box::pin(async move {
            let Some(value) = bearer(parts) else {
                return Ok(None);
            };
            match self.store.find(&digest(value), &self.kind).await? {
                Some(id) => self.provider.find_by_id(id).await,
                None => Ok(None),
            }
        })
    }
    fn login<'a>(
        &'a self,
        _parts: &'a Parts,
        user: &'a U,
        _remember: bool,
    ) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let value = random_secret();
            self.store
                .create(
                    &digest(&value),
                    user.auth_id(),
                    &self.kind,
                    expires_at(self.ttl_seconds),
                )
                .await?;
            Ok(AuthTicket {
                token: Some(value),
                ..AuthTicket::default()
            })
        })
    }
    fn logout<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async move {
            let value = bearer(parts).ok_or("missing token")?;
            self.store.revoke(&digest(value), &self.kind).await?;
            Ok(AuthTicket::default())
        })
    }
}
