//! Built-in session drivers, one file each, like `driver/` in
//! `nakara-authentication`. None depends on another framework module:
//!
//! - `database`: `DatabaseSessionStore`, rows in a table, queried through a
//!   `SessionDatabase` bound in the container (`nakara-database` provides one
//!   with its `session` feature; this crate never depends on it);
//! - `redis`: `RedisSessionStore`, one expiring key per session (feature
//!   `redis`, which depends on the `redis` library only);
//! - `file`: `FileStore`, one file per session;
//! - `array`: `MemoryStore`, in-process;
//! - `cookie`: the session encrypted into the cookie.
//!
//! `database`, `redis`, `file`, and `array` keep sessions on the server and
//! implement `SessionStore`. Stores the framework does not ship (DynamoDB,
//! Redis, ...) implement `SessionStore` in the application and are
//! registered with `SessionProvider::extend`. The cookie driver has no
//! server-side state, so it is not a `SessionStore`.

pub(crate) mod cookie;
pub mod database;
pub mod file;
pub mod memory;
#[cfg(feature = "redis")]
pub mod redis;

use std::{
    future::Future,
    pin::Pin,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::SessionError;

pub(crate) use cookie::CookieDriver;
pub use database::{DatabaseSessionStore, SessionDatabase, SessionDatabaseService, SessionTarget};
pub use file::FileStore;
pub use memory::MemoryStore;
#[cfg(feature = "redis")]
pub use redis::RedisSessionStore;

pub type SessionFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SessionError>> + Send + 'a>>;

/// A session read back from a `SessionStore`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSession {
    /// What `SessionStore::write` received.
    pub payload: String,
    /// Unix seconds.
    pub expires_at: i64,
}

/// Server-side session storage.
/// Built in: `DatabaseSessionStore`, `RedisSessionStore`, `FileStore`, and
/// `MemoryStore`.
/// Implement it for other backends and register it with
/// `SessionProvider::extend`.
///
/// `key` is the SHA-256 hex digest of the session id, so stored data never
/// contains a usable id. Stores enforce expiry: `read` returns `None` for an
/// expired session.
pub trait SessionStore: Send + Sync {
    fn read<'a>(&'a self, key: &'a str) -> SessionFuture<'a, Option<StoredSession>>;
    /// Creates or replaces the session.
    fn write<'a>(
        &'a self,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()>;
    /// Removing a missing session is not an error.
    fn destroy<'a>(&'a self, key: &'a str) -> SessionFuture<'a, ()>;

    /// Removes stored sessions whose `expires_at` is at or before `before`
    /// (Unix seconds), and returns how many. Run it from a command or a
    /// scheduler (`session:prune`), never while serving a request.
    /// Implementations work in bounded batches and must not remove a
    /// session that a concurrent request has just renewed. Stores whose
    /// backend expires sessions itself return `Ok(0)`; stores that cannot
    /// prune keep this default, which fails with
    /// `SessionError::unsupported`.
    fn prune(&self, before: i64) -> SessionFuture<'_, u64> {
        let _ = before;
        Box::pin(async {
            Err(SessionError::unsupported(
                "prune",
                "this store does not implement it",
            ))
        })
    }
}

/// Expired sessions removed per statement or between pauses while
/// pruning, so a prune never holds long locks or blocks other work.
pub const PRUNE_BATCH: u64 = 1_000;

/// Current Unix time in seconds, for stores checking `expires_at`.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
#[path = "../../tests/unit/driver/test_support.rs"]
pub(crate) mod test_support;
