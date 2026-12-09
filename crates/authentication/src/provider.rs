use crate::AuthFuture;

/// The application's user model.
/// Only the identifier is required: passwords are checked by the
/// `UserProvider`, and tokens and sessions are stored by `CredentialStore`.
pub trait Authenticatable: Clone + Send + Sync + 'static {
    type Id: Clone + Send + Sync + serde::Serialize + serde::de::DeserializeOwned + 'static;

    /// Primary key stored with tokens and sessions.
    fn auth_id(&self) -> Self::Id;
}

/// Loads users for the configured guards.
pub trait UserProvider<U: Authenticatable>: Send + Sync + 'static {
    /// Used on every authenticated request, so roles and other fields are
    /// always current. `Ok(None)` when the user no longer exists.
    fn find_by_id(&self, id: U::Id) -> AuthFuture<'_, Option<U>>;

    /// Finds the user by `uid` (for example the email) and checks `password`.
    /// Implementations must spend comparable time when the user does not
    /// exist (hash `password` anyway) so response time does not reveal
    /// registered accounts, and should rehash outdated password hashes.
    fn verify_credentials<'a>(
        &'a self,
        uid: &'a str,
        password: &'a str,
    ) -> AuthFuture<'a, Option<U>>;
}
