//! HTTP sessions with configurable storage drivers:
//!
//! - `SessionConfig` (`src/config/session.rs`): driver in use, each
//!   driver's own settings, lifetime, cookie;
//! - built-in drivers `database` (queries go through a `SessionDatabase`
//!   bound in the container), `redis` (feature `redis`), `file`, `cookie`
//!   (encrypted), and `array` (in-process); any other store (DynamoDB, Redis, ...)
//!   implements `SessionStore` and is registered with
//!   `SessionProvider::extend`. Of the framework this crate depends only on
//!   `nakara-core` and `nakara-http`;
//! - `SessionProvider` binds the `SessionManager`; the `start` middleware
//!   loads and saves the `Session` around each request; `session:prune`
//!   removes expired sessions from the database and file stores;
//! - `Session`: per-request values, flash data, `regenerate`, and the CSRF
//!   token checked by the `verify_csrf` middleware.

pub mod commands;
mod config;
pub mod driver;
mod error;
mod manager;
mod middleware;
mod module;
mod session;

pub use config::{
    CookieDriverConfig, DatabaseDriverConfig, FileDriverConfig, RedisDriverConfig, SameSite,
    SessionConfig, SessionDriverConfig,
};
#[cfg(feature = "redis")]
pub use driver::RedisSessionStore;
pub use driver::{
    DatabaseSessionStore, FileStore, MemoryStore, PRUNE_BATCH, SessionDatabase,
    SessionDatabaseService, SessionFuture, SessionStore, SessionTarget, StoredSession, now,
};
pub use error::SessionError;
pub use manager::{DriverContext, SessionManager, SessionManagerBuilder, StoreFactory};
pub use middleware::{start_http, verify_csrf_http};
pub use module::SessionProvider;
pub use session::{
    CSRF_HEADER, CsrfToken, FORM_FIELD, Session, TOKEN_KEY, VerifiedCsrf, supplied_csrf_token,
};

pub mod prelude {
    pub use crate::{
        CsrfToken, SameSite, Session, SessionConfig, SessionDriverConfig, SessionError,
        SessionManager, SessionProvider, SessionStore, VerifiedCsrf,
    };
}
