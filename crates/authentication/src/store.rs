use std::{future::Future, pin::Pin};

pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// An access token as the store keeps it. The token itself is never stored,
/// only its SHA-256 hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessToken<I> {
    /// Identifies the token for listing and revoking. The store chooses the
    /// format (a number, a UUID, a ULID). Empty when the store does not give
    /// tokens ids.
    pub id: String,
    pub user_id: I,
    pub name: String,
    /// Names of what the token may do. `*` allows everything.
    pub abilities: Vec<String>,
    /// Unix seconds of the last authenticated request; `None` if unused or
    /// not recorded.
    pub last_used_at: Option<i64>,
    /// Unix seconds; `None` for a token that never expires or when the store
    /// does not report it.
    pub expires_at: Option<i64>,
}

impl<I> AccessToken<I> {
    /// Whether the token carries `ability` or the `*` ability.
    pub fn can(&self, ability: &str) -> bool {
        self.abilities
            .iter()
            .any(|granted| granted == "*" || granted == ability)
    }
}

/// What `CredentialStore::create_token` persists.
#[derive(Clone, Debug)]
pub struct NewAccessToken<'a, I> {
    pub hash: &'a str,
    pub user_id: I,
    /// Guard name; tokens of one guard are rejected by another.
    pub kind: &'a str,
    pub name: &'a str,
    pub abilities: &'a [String],
    /// Unix seconds; `None` for a token that never expires.
    pub expires_at: Option<i64>,
}

const NOT_KEPT: &str = "this CredentialStore does not keep token names and abilities";

/// Storage for the `token` driver's access tokens, implemented by the
/// application, for example over an `auth_access_tokens` table.
/// `nakara-database` ships one for its query builder (`SqlCredentialStore`);
/// another ORM or library implements this trait itself. Only SHA-256 hashes of
/// tokens are persisted, tagged with the guard name (`kind`). The store
/// enforces expiry and revocation. Sessions are stored by `nakara_session`
/// instead.
///
/// Tokens without an expiry (`None`) never expire and are never pruned.
///
/// `create`, `find`, and `revoke` are enough to log in and out. A store that
/// also implements the methods below gives tokens a name, abilities, a
/// last-used time, and revocation by id. Their defaults are built on the
/// three required methods: tokens have no name, every ability (`*`), and
/// cannot be listed or revoked by id.
pub trait CredentialStore<I>: Send + Sync
where
    I: Clone + Send + Sync + 'static,
{
    fn create<'a>(
        &'a self,
        hash: &'a str,
        user_id: I,
        kind: &'a str,
        expires: Option<i64>,
    ) -> StoreFuture<'a, ()>;
    /// The user id of a live token; `None` when unknown, expired, or revoked.
    /// `create` takes the expiry in Unix seconds, or `None` for a token that
    /// never expires.
    fn find<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, Option<I>>;
    fn revoke<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, ()>;

    /// Stores a named token with abilities and returns its id. The default
    /// accepts only the `*` ability, so a store that cannot keep abilities
    /// never issues a token that is wider than asked for.
    fn create_token<'a>(&'a self, token: NewAccessToken<'a, I>) -> StoreFuture<'a, String> {
        Box::pin(async move {
            if token.abilities.len() != 1 || token.abilities[0] != "*" {
                return Err(NOT_KEPT.to_owned());
            }
            self.create(token.hash, token.user_id, token.kind, token.expires_at)
                .await?;
            Ok(String::new())
        })
    }

    /// Like `find`, with the token's details.
    fn find_token<'a>(
        &'a self,
        hash: &'a str,
        kind: &'a str,
    ) -> StoreFuture<'a, Option<AccessToken<I>>> {
        Box::pin(async move {
            Ok(self.find(hash, kind).await?.map(|user_id| AccessToken {
                id: String::new(),
                user_id,
                name: String::new(),
                abilities: vec!["*".to_owned()],
                last_used_at: None,
                expires_at: None,
            }))
        })
    }

    /// Records `at` (Unix seconds) as the last use of token `id`. The guard
    /// calls it at most once a minute per token.
    fn touch<'a>(&'a self, _id: &'a str, _at: i64) -> StoreFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    /// The live tokens of `user_id`, newest first.
    fn list<'a>(&'a self, _user_id: I, _kind: &'a str) -> StoreFuture<'a, Vec<AccessToken<I>>> {
        Box::pin(async { Err("this CredentialStore does not list tokens".to_owned()) })
    }

    /// Revokes token `id` if it belongs to `user_id`; `false` when none matched.
    fn revoke_by_id<'a>(
        &'a self,
        _user_id: I,
        _kind: &'a str,
        _id: &'a str,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async { Err("this CredentialStore does not revoke tokens by id".to_owned()) })
    }

    /// Revokes every token of `user_id` on guard `kind`, except token
    /// `except_id` when given (to keep the current device logged in). Returns
    /// how many were removed.
    fn revoke_all<'a>(
        &'a self,
        _user_id: I,
        _kind: &'a str,
        _except_id: Option<&'a str>,
    ) -> StoreFuture<'a, u64> {
        Box::pin(async {
            Err("this CredentialStore does not revoke all tokens of a user".to_owned())
        })
    }

    /// Deletes tokens that expired at or before `before` (Unix seconds), on
    /// every guard, and returns how many. Run by `auth:prune-tokens`.
    fn prune(&self, _before: i64) -> StoreFuture<'_, u64> {
        Box::pin(async { Err("this CredentialStore does not prune tokens".to_owned()) })
    }
}
