//! SQL implementation of `nakara_cache::CacheDatabase` over this crate's
//! `Database`. Enabled by the `cache` feature; `DatabaseProvider` binds it as
//! `CacheDatabaseService`. Bind your own service to store the cache with
//! another library or layout.

use base64::{Engine, engine::general_purpose::STANDARD};
use nakara_cache::{CacheDatabase, CacheFuture, CacheTarget, StoredEntry};

use crate::{Conditions, Database, DatabaseError, DatabaseResult, OnConflict, Pools, QueryChain};

/// Table `key` (`VARCHAR(64)` primary key), `value` (`TEXT`, base64), and
/// `expires_at` (`BIGINT`, Unix milliseconds). Table and connection names
/// come from `DatabaseStoreConfig`, which only accepts plain identifiers.
pub struct SqlCacheDatabase {
    default: Database,
    pools: Option<Pools>,
}

impl SqlCacheDatabase {
    pub fn new(default: Database, pools: Option<Pools>) -> Self {
        Self { default, pools }
    }

    fn database(&self, target: CacheTarget<'_>) -> DatabaseResult<Database> {
        let Some(name) = target.connection else {
            return Ok(self.default.clone());
        };
        self.pools
            .as_ref()
            .and_then(|pools| Database::named(pools, name))
            .ok_or_else(|| {
                DatabaseError::configuration(format!(
                    "connection `{name}` is not open; check its settings"
                ))
            })
    }

    async fn find(
        &self,
        target: CacheTarget<'_>,
        key: &str,
    ) -> DatabaseResult<Option<StoredEntry>> {
        let row = self
            .database(target)?
            .table(target.table)?
            .select(["value", "expires_at"])?
            .where_eq("key", key)?
            .first()
            .await?;
        row.map(|row| {
            let text = row.try_get_text("value")?;
            let value = STANDARD.decode(text).map_err(|error| {
                DatabaseError::configuration(format!("cache value is not base64: {error}"))
            })?;
            Ok(StoredEntry {
                value,
                expires_at: row.try_get("expires_at")?,
            })
        })
        .transpose()
    }

    async fn upsert(
        &self,
        target: CacheTarget<'_>,
        key: &str,
        entry: StoredEntry,
    ) -> DatabaseResult<()> {
        self.database(target)?
            .insert_into(target.table)?
            .value("key", key)?
            .value("value", STANDARD.encode(entry.value))?
            .value("expires_at", entry.expires_at)?
            .on_conflict(OnConflict::columns(["key"])?.update_columns(["value", "expires_at"])?)
            .execute()
            .await?;
        Ok(())
    }

    async fn remove(&self, target: CacheTarget<'_>, key: &str) -> DatabaseResult<()> {
        self.database(target)?
            .delete_from(target.table)?
            .where_eq("key", key)?
            .execute()
            .await?;
        Ok(())
    }

    async fn remove_all(&self, target: CacheTarget<'_>) -> DatabaseResult<u64> {
        Ok(self
            .database(target)?
            .delete_from(target.table)?
            .execute()
            .await?
            .rows_affected())
    }

    async fn remove_expired(&self, target: CacheTarget<'_>, before: i64) -> DatabaseResult<u64> {
        Ok(self
            .database(target)?
            .delete_from(target.table)?
            .where_lte("expires_at", before)?
            .execute()
            .await?
            .rows_affected())
    }
}

fn failure(error: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("database cache: {error}")
}

impl CacheDatabase for SqlCacheDatabase {
    fn read<'a>(
        &'a self,
        target: CacheTarget<'a>,
        key: &'a str,
    ) -> CacheFuture<'a, Option<StoredEntry>> {
        Box::pin(async move { self.find(target, key).await.map_err(failure) })
    }

    fn write<'a>(
        &'a self,
        target: CacheTarget<'a>,
        key: &'a str,
        entry: StoredEntry,
    ) -> CacheFuture<'a, ()> {
        Box::pin(async move { self.upsert(target, key, entry).await.map_err(failure) })
    }

    fn destroy<'a>(&'a self, target: CacheTarget<'a>, key: &'a str) -> CacheFuture<'a, ()> {
        Box::pin(async move { self.remove(target, key).await.map_err(failure) })
    }

    fn clear<'a>(&'a self, target: CacheTarget<'a>) -> CacheFuture<'a, u64> {
        Box::pin(async move { self.remove_all(target).await.map_err(failure) })
    }

    fn prune<'a>(&'a self, target: CacheTarget<'a>, before: i64) -> CacheFuture<'a, u64> {
        Box::pin(async move { self.remove_expired(target, before).await.map_err(failure) })
    }
}
