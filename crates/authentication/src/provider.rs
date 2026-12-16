use crate::AuthFuture;

/// The application's user model.
/// Only the identifier is required: passwords are checked by the
/// `UserProvider`, and tokens and sessions are stored by `CredentialStore`.
pub trait Authenticatable: Clone + Send + Sync + 'static {
    type Id: Clone + Send + Sync + serde::Serialize + serde::de::DeserializeOwned + 'static;

    /// Primary key stored with tokens and sessions.
    fn auth_id(&self) -> Self::Id;

    /// A value that changes when every session of this user must end, for
    /// example a digest of the password hash or a `session_version` column.
    /// The session guard stores it at login and treats a request whose stored
    /// value differs from the current one as a guest. `None` (the default)
    /// turns the check off. It works with every session driver, including
    /// `cookie`, which keeps nothing on the server.
    fn session_version(&self) -> Option<String> {
        None
    }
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
