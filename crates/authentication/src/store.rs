use std::{future::Future, pin::Pin};

pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Storage for the `token` driver's access tokens, implemented by the
/// application (for example over an `auth_access_tokens` table). Only
/// SHA-256 hashes of tokens are persisted, tagged with the guard name
/// (`kind`). The store enforces expiry and revocation. Sessions are stored
/// by `nakara_session` instead.
pub trait CredentialStore<I>: Send + Sync
where
    I: Clone + Send + Sync + 'static,
{
    fn create<'a>(
        &'a self,
        hash: &'a str,
        user_id: I,
        kind: &'a str,
        expires: i64,
    ) -> StoreFuture<'a, ()>;
    /// The user id of a live token; `None` when unknown, expired, or revoked.
    fn find<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, Option<I>>;
    fn revoke<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, ()>;
}
