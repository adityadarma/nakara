//! SQL implementation of `nakara_session::SessionDatabase` over this crate's
//! `Database`. Enabled by the `session` feature; `DatabaseProvider` binds it as
//! `SessionDatabaseService`. Bind your own service to store sessions with
//! another library or layout.

use nakara_session::{
    PRUNE_BATCH, SessionDatabase, SessionError, SessionFuture, SessionTarget, StoredSession,
};

use crate::{Conditions, Database, DatabaseError, DatabaseResult, OnConflict, Pools, QueryChain};

/// Table `id` (`VARCHAR(64)` primary key), `payload` (`TEXT`), `expires_at`
/// (`BIGINT`, Unix seconds). Table and connection names come from
/// `DatabaseDriverConfig`, which only accepts plain identifiers.
pub struct SqlSessionDatabase {
    default: Database,
    pools: Option<Pools>,
}

impl SqlSessionDatabase {
    pub fn new(default: Database, pools: Option<Pools>) -> Self {
        Self { default, pools }
    }

    fn database(&self, target: SessionTarget<'_>) -> DatabaseResult<Database> {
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
}

fn failure(error: impl std::fmt::Display) -> SessionError {
    SessionError::new(format!("database store: {error}"))
}

impl SqlSessionDatabase {
    async fn find(
        &self,
        target: SessionTarget<'_>,
        key: &str,
    ) -> DatabaseResult<Option<StoredSession>> {
        let row = self
            .database(target)?
            .table(target.table)?
            .select(["payload", "expires_at"])?
            .where_eq("id", key)?
            .first()
            .await?;
        row.map(|row| {
            Ok(StoredSession {
                payload: row.try_get_text("payload")?,
                expires_at: row.try_get("expires_at")?,
            })
        })
        .transpose()
    }

    async fn upsert(
        &self,
        target: SessionTarget<'_>,
        key: &str,
        payload: &str,
        expires_at: i64,
    ) -> DatabaseResult<()> {
        self.database(target)?
            .insert_into(target.table)?
            .value("id", key)?
            .value("payload", payload)?
            .value("expires_at", expires_at)?
            .on_conflict(OnConflict::columns(["id"])?.update_columns(["payload", "expires_at"])?)
            .execute()
            .await?;
        Ok(())
    }

    async fn remove(&self, target: SessionTarget<'_>, key: &str) -> DatabaseResult<()> {
        self.database(target)?
            .delete_from(target.table)?
            .where_eq("id", key)?
            .execute()
            .await?;
        Ok(())
    }

    async fn remove_expired(&self, target: SessionTarget<'_>, before: i64) -> DatabaseResult<u64> {
        let db = self.database(target)?;
        let mut removed = 0;
        loop {
            let expired = db
                .table(target.table)?
                .select(["id"])?
                .where_lte("expires_at", before)?
                .limit(PRUNE_BATCH)
                .get()
                .await?
                .iter()
                .map(|row| row.try_get::<String, _>("id"))
                .collect::<Result<Vec<_>, _>>()?;
            if expired.is_empty() {
                return Ok(removed);
            }
            let fetched = expired.len() as u64;
            // Re-checking `expires_at` keeps a session that was refreshed
            // after the read above.
            removed += db
                .delete_from(target.table)?
                .where_in("id", expired)?
                .where_lte("expires_at", before)?
                .execute()
                .await?
                .rows_affected();
            if fetched < PRUNE_BATCH {
                return Ok(removed);
            }
            tokio::task::yield_now().await;
        }
    }
}

impl SessionDatabase for SqlSessionDatabase {
    fn read<'a>(
        &'a self,
        target: SessionTarget<'a>,
        key: &'a str,
    ) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async move { self.find(target, key).await.map_err(failure) })
    }

    fn write<'a>(
        &'a self,
        target: SessionTarget<'a>,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()> {
        Box::pin(async move {
            self.upsert(target, key, payload, expires_at)
                .await
                .map_err(failure)
        })
    }

    fn destroy<'a>(&'a self, target: SessionTarget<'a>, key: &'a str) -> SessionFuture<'a, ()> {
        Box::pin(async move { self.remove(target, key).await.map_err(failure) })
    }

    fn prune<'a>(&'a self, target: SessionTarget<'a>, before: i64) -> SessionFuture<'a, u64> {
        Box::pin(async move { self.remove_expired(target, before).await.map_err(failure) })
    }
}
