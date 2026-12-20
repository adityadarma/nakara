use std::sync::Arc;

use super::{SessionFuture, SessionStore, StoredSession, now};
use crate::{DriverContext, SessionDriverConfig};

/// Where a session lives in the database: the optional named connection and
/// the table, both taken from `DatabaseDriverConfig` and already checked to
/// be plain identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionTarget<'a> {
    pub connection: Option<&'a str>,
    pub table: &'a str,
}

/// Storage operations behind the `database` driver. This crate does not know
/// how they are executed: `nakara-database` provides an SQL implementation
/// with its `session` feature, and an application can bind its own
/// `SessionDatabaseService` (another database library, extra columns, a
/// different layout) without touching the framework ORM.
///
/// `key` is the SHA-256 hex digest of the session id. `read` may return an
/// expired row; `DatabaseSessionStore` checks `expires_at` and removes it.
pub trait SessionDatabase: Send + Sync {
    fn read<'a>(
        &'a self,
        target: SessionTarget<'a>,
        key: &'a str,
    ) -> SessionFuture<'a, Option<StoredSession>>;

    /// Creates or replaces the session.
    fn write<'a>(
        &'a self,
        target: SessionTarget<'a>,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()>;

    /// Removing a missing session is not an error.
    fn destroy<'a>(&'a self, target: SessionTarget<'a>, key: &'a str) -> SessionFuture<'a, ()>;

    /// Removes rows whose `expires_at` is at or before `before`, in bounded
    /// batches of `PRUNE_BATCH`, and returns how many. Implementations must
    /// not remove a session a concurrent request has just renewed.
    fn prune<'a>(&'a self, target: SessionTarget<'a>, before: i64) -> SessionFuture<'a, u64>;
}

/// The `SessionDatabase` the `database` driver uses. `DatabaseProvider` binds
/// it with the `session` feature of `nakara-database`; bind your own to
/// replace it.
#[derive(Clone)]
pub struct SessionDatabaseService(pub Arc<dyn SessionDatabase>);

/// Built-in `database` driver. It owns the session rules (expiry on read)
/// and delegates every query to the `SessionDatabase` in the container.
pub struct DatabaseSessionStore {
    database: Arc<dyn SessionDatabase>,
    connection: Option<String>,
    table: String,
}

impl DatabaseSessionStore {
    pub fn new(
        database: Arc<dyn SessionDatabase>,
        connection: Option<String>,
        table: impl Into<String>,
    ) -> Self {
        Self {
            database,
            connection,
            table: table.into(),
        }
    }

    pub fn factory(ctx: &DriverContext<'_>) -> Result<Arc<dyn SessionStore>, String> {
        let SessionDriverConfig::Database(config) = ctx.config() else {
            return Err("expected a database driver config".into());
        };
        let table = config.table_name()?;
        let connection = config.connection_name()?.map(str::to_owned);
        let service = ctx.container().get::<SessionDatabaseService>().ok_or(
            "needs a SessionDatabaseService in the container; enable the `session` feature of the database crate or bind your own",
        )?;
        Ok(Arc::new(Self::new(service.0.clone(), connection, table)))
    }

    fn target(&self) -> SessionTarget<'_> {
        SessionTarget {
            connection: self.connection.as_deref(),
            table: &self.table,
        }
    }
}

impl SessionStore for DatabaseSessionStore {
    fn read<'a>(&'a self, key: &'a str) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async move {
            let Some(session) = self.database.read(self.target(), key).await? else {
                return Ok(None);
            };
            if session.expires_at <= now() {
                self.destroy(key).await?;
                return Ok(None);
            }
            Ok(Some(session))
        })
    }

    fn write<'a>(
        &'a self,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()> {
        self.database.write(self.target(), key, payload, expires_at)
    }

    fn destroy<'a>(&'a self, key: &'a str) -> SessionFuture<'a, ()> {
        self.database.destroy(self.target(), key)
    }

    fn prune(&self, before: i64) -> SessionFuture<'_, u64> {
        self.database.prune(self.target(), before)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/driver/database.rs"]
mod tests;
