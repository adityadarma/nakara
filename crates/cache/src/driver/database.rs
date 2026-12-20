use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};

use crate::CacheStoreConfig;
use crate::{Cache, CacheFuture, StoreContext};

/// Where a store lives in the database: the optional named connection and
/// the table, both taken from `DatabaseStoreConfig` and already checked to
/// be plain identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheTarget<'a> {
    pub connection: Option<&'a str>,
    pub table: &'a str,
}

/// One stored entry. `expires_at` is Unix milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEntry {
    pub value: Vec<u8>,
    pub expires_at: i64,
}

/// Storage operations behind the `database` store. This crate does not know
/// how they are executed: `nakara-database` provides an SQL implementation
/// with its `cache` feature, and an application can bind its own
/// `CacheDatabaseService` (another database library or layout).
///
/// `key` is the SHA-256 hex digest of the cache key. `read` may return an
/// expired row; `DatabaseCache` checks `expires_at` and removes it. The
/// table belongs to one store: `clear` removes every row of it.
pub trait CacheDatabase: Send + Sync {
    fn read<'a>(
        &'a self,
        target: CacheTarget<'a>,
        key: &'a str,
    ) -> CacheFuture<'a, Option<StoredEntry>>;

    /// Creates or replaces the entry.
    fn write<'a>(
        &'a self,
        target: CacheTarget<'a>,
        key: &'a str,
        entry: StoredEntry,
    ) -> CacheFuture<'a, ()>;

    /// Removing a missing entry is not an error.
    fn destroy<'a>(&'a self, target: CacheTarget<'a>, key: &'a str) -> CacheFuture<'a, ()>;

    /// Removes every entry of the table and returns how many.
    fn clear<'a>(&'a self, target: CacheTarget<'a>) -> CacheFuture<'a, u64>;

    /// Removes entries whose `expires_at` is at or before `before` and
    /// returns how many.
    fn prune<'a>(&'a self, target: CacheTarget<'a>, before: i64) -> CacheFuture<'a, u64>;
}

/// The `CacheDatabase` the `database` store uses. `DatabaseProvider` binds it
/// with the `cache` feature of `nakara-database`; bind your own to replace it.
#[derive(Clone)]
pub struct CacheDatabaseService(pub Arc<dyn CacheDatabase>);

/// Built-in `database` store. It owns the cache rules (expiry on read) and
/// delegates every query to the `CacheDatabase` in the container.
pub struct DatabaseCache {
    database: Arc<dyn CacheDatabase>,
    connection: Option<String>,
    table: String,
}

impl DatabaseCache {
    pub fn new(
        database: Arc<dyn CacheDatabase>,
        connection: Option<String>,
        table: impl Into<String>,
    ) -> Self {
        Self {
            database,
            connection,
            table: table.into(),
        }
    }

    pub(crate) fn factory(ctx: &StoreContext<'_>) -> Result<Arc<dyn Cache>, String> {
        let CacheStoreConfig::Database(config) = ctx.config() else {
            return Err("expected a database store config".into());
        };
        let table = config.table_name()?;
        let connection = config.connection_name()?.map(str::to_owned);
        let service = ctx.container().get::<CacheDatabaseService>().ok_or(
            "needs a CacheDatabaseService in the container; enable the `cache` feature of the database crate or bind your own",
        )?;
        Ok(Arc::new(Self::new(service.0.clone(), connection, table)))
    }

    fn target(&self) -> CacheTarget<'_> {
        CacheTarget {
            connection: self.connection.as_deref(),
            table: &self.table,
        }
    }
}

fn hash(key: &str) -> String {
    format!("{:x}", Sha256::digest(key.as_bytes()))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

impl Cache for DatabaseCache {
    fn get<'a>(&'a self, key: &'a str) -> CacheFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            let key = hash(key);
            let Some(entry) = self.database.read(self.target(), &key).await? else {
                return Ok(None);
            };
            if entry.expires_at <= now_millis() {
                self.database.destroy(self.target(), &key).await?;
                return Ok(None);
            }
            Ok(Some(entry.value))
        })
    }

    fn set<'a>(&'a self, key: &'a str, value: Vec<u8>, ttl: Duration) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let expires_at =
                now_millis().saturating_add(ttl.as_millis().min(i64::MAX as u128) as i64);
            self.database
                .write(self.target(), &hash(key), StoredEntry { value, expires_at })
                .await
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> CacheFuture<'a, ()> {
        Box::pin(async move { self.database.destroy(self.target(), &hash(key)).await })
    }

    fn clear(&self) -> CacheFuture<'_, u64> {
        self.database.clear(self.target())
    }

    fn prune(&self) -> CacheFuture<'_, u64> {
        Box::pin(async move { self.database.prune(self.target(), now_millis()).await })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/driver/database.rs"]
mod tests;
