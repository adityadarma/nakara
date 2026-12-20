//! SQL implementation of `nakara_queue::QueueDatabase` over this crate's
//! `Database`. Enabled by the `queue` feature; `DatabaseProvider` binds it as
//! `QueueDatabaseService`. Bind your own service to store jobs with another
//! ORM or table layout.

use nakara_queue::{
    FailedRow, JobUpdate, NewJob, QueueDatabase, QueueFuture, QueueStats, QueueTarget,
};

use crate::{Conditions, Database, DatabaseError, DatabaseResult, Pools, QueryChain};

/// Table `id` (auto-increment, claim order), `payload` (`TEXT`),
/// `available_at` (`BIGINT`, Unix ms), `lease_token` (nullable), `lease_until`
/// (`BIGINT`, Unix ms, `0` when free), and `failed_at` (nullable, Unix ms).
/// Table and connection names come from `DatabaseQueueConfig`, which only
/// accepts plain identifiers.
///
/// A claim reads the oldest claimable row, then takes it with one `UPDATE`
/// that repeats the conditions, so two workers never both succeed.
pub struct SqlQueueDatabase {
    default: Database,
    pools: Option<Pools>,
}

/// Candidates read per claim before giving up because other workers won them all.
const CLAIM_ATTEMPTS: usize = 8;

impl SqlQueueDatabase {
    pub fn new(default: Database, pools: Option<Pools>) -> Self {
        Self { default, pools }
    }

    fn database(&self, target: QueueTarget<'_>) -> DatabaseResult<Database> {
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

    async fn add(&self, target: QueueTarget<'_>, job: NewJob) -> DatabaseResult<()> {
        self.database(target)?
            .insert_into(target.table)?
            .value("payload", job.payload)?
            .value("available_at", job.available_at)?
            .value("lease_until", 0_i64)?
            .execute()
            .await?;
        Ok(())
    }

    async fn take(
        &self,
        target: QueueTarget<'_>,
        now: i64,
        lease_until: i64,
        token: &str,
    ) -> DatabaseResult<Option<String>> {
        let database = self.database(target)?;
        for _ in 0..CLAIM_ATTEMPTS {
            let candidate = database
                .table(target.table)?
                .select(["id"])?
                .where_null("failed_at")?
                .where_lte("available_at", now)?
                .where_lte("lease_until", now)?
                .order_by_asc("id")?
                .first()
                .await?;
            let Some(candidate) = candidate else {
                return Ok(None);
            };
            let id: i64 = candidate.try_get("id")?;
            let taken = database
                .update(target.table)?
                .set("lease_token", token)?
                .set("lease_until", lease_until)?
                .where_eq("id", id)?
                .where_null("failed_at")?
                .where_lte("available_at", now)?
                .where_lte("lease_until", now)?
                .execute()
                .await?
                .rows_affected();
            if taken == 0 {
                continue;
            }
            let row = database
                .table(target.table)?
                .select(["payload"])?
                .where_eq("lease_token", token)?
                .first()
                .await?;
            return row.map(|row| row.try_get_text("payload")).transpose();
        }
        Ok(None)
    }

    async fn settle(
        &self,
        target: QueueTarget<'_>,
        token: &str,
        update: JobUpdate,
    ) -> DatabaseResult<bool> {
        let database = self.database(target)?;
        let changed = match update {
            JobUpdate::Ack => database
                .delete_from(target.table)?
                .where_eq("lease_token", token)?
                .execute()
                .await?
                .rows_affected(),
            JobUpdate::Retry {
                payload,
                available_at,
            } => database
                .update(target.table)?
                .set("payload", payload)?
                .set("available_at", available_at)?
                .set("lease_token", Option::<String>::None)?
                .set("lease_until", 0_i64)?
                .where_eq("lease_token", token)?
                .execute()
                .await?
                .rows_affected(),
            JobUpdate::Fail { payload, failed_at } => database
                .update(target.table)?
                .set("payload", payload)?
                .set("failed_at", failed_at)?
                .set("lease_token", Option::<String>::None)?
                .set("lease_until", 0_i64)?
                .where_eq("lease_token", token)?
                .execute()
                .await?
                .rows_affected(),
        };
        Ok(changed > 0)
    }

    async fn failed_rows(&self, target: QueueTarget<'_>) -> DatabaseResult<Vec<FailedRow>> {
        let rows = self
            .database(target)?
            .table(target.table)?
            .select(["id", "payload"])?
            .where_not_null("failed_at")?
            .order_by_desc("id")?
            .get()
            .await?;
        rows.into_iter()
            .map(|row| {
                let id: i64 = row.try_get("id")?;
                Ok(FailedRow {
                    id: id.to_string(),
                    payload: row.try_get_text("payload")?,
                })
            })
            .collect()
    }

    async fn restore(
        &self,
        target: QueueTarget<'_>,
        id: &str,
        payload: String,
        available_at: i64,
    ) -> DatabaseResult<bool> {
        let Ok(id) = id.parse::<i64>() else {
            return Ok(false);
        };
        let changed = self
            .database(target)?
            .update(target.table)?
            .set("payload", payload)?
            .set("available_at", available_at)?
            .set("failed_at", Option::<i64>::None)?
            .where_eq("id", id)?
            .where_not_null("failed_at")?
            .execute()
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    async fn count(&self, target: QueueTarget<'_>, now: i64) -> DatabaseResult<QueueStats> {
        let database = self.database(target)?;
        let table = || database.table(target.table);
        let ready = table()?
            .where_null("failed_at")?
            .where_lte("available_at", now)?
            .where_lte("lease_until", now)?
            .count()
            .await?;
        let delayed = table()?
            .where_null("failed_at")?
            .where_gt("available_at", now)?
            .where_lte("lease_until", now)?
            .count()
            .await?;
        let leased = table()?
            .where_null("failed_at")?
            .where_gt("lease_until", now)?
            .count()
            .await?;
        let failed = table()?.where_not_null("failed_at")?.count().await?;
        Ok(QueueStats {
            ready: ready as u64,
            delayed: delayed as u64,
            leased: leased as u64,
            failed: failed as u64,
        })
    }
}

fn failure(error: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("database queue: {error}")
}

impl QueueDatabase for SqlQueueDatabase {
    fn insert<'a>(&'a self, target: QueueTarget<'a>, job: NewJob) -> QueueFuture<'a, ()> {
        Box::pin(async move { self.add(target, job).await.map_err(failure) })
    }

    fn claim<'a>(
        &'a self,
        target: QueueTarget<'a>,
        now: i64,
        lease_until: i64,
        token: &'a str,
    ) -> QueueFuture<'a, Option<String>> {
        Box::pin(async move {
            self.take(target, now, lease_until, token)
                .await
                .map_err(failure)
        })
    }

    fn finish<'a>(
        &'a self,
        target: QueueTarget<'a>,
        token: &'a str,
        update: JobUpdate,
    ) -> QueueFuture<'a, bool> {
        Box::pin(async move { self.settle(target, token, update).await.map_err(failure) })
    }

    fn failed<'a>(&'a self, target: QueueTarget<'a>) -> QueueFuture<'a, Vec<FailedRow>> {
        Box::pin(async move { self.failed_rows(target).await.map_err(failure) })
    }

    fn revive<'a>(
        &'a self,
        target: QueueTarget<'a>,
        id: &'a str,
        payload: String,
        available_at: i64,
    ) -> QueueFuture<'a, bool> {
        Box::pin(async move {
            self.restore(target, id, payload, available_at)
                .await
                .map_err(failure)
        })
    }

    fn stats<'a>(&'a self, target: QueueTarget<'a>, now: i64) -> QueueFuture<'a, QueueStats> {
        Box::pin(async move { self.count(target, now).await.map_err(failure) })
    }
}
