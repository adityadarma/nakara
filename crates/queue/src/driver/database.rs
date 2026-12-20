use std::sync::Arc;

use crate::{
    Claim, ConnectionContext, Envelope, FailedJob, Outcome, Queue, QueueConnectionConfig,
    QueueFuture, QueueStats, failed_job, unix_millis,
};

/// Where a queue lives in the database: the optional named connection and
/// the table, both taken from `DatabaseQueueConfig` and already checked to
/// be plain identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueTarget<'a> {
    pub connection: Option<&'a str>,
    pub table: &'a str,
}

/// A job to store, ready at `available_at` (Unix milliseconds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewJob {
    pub payload: String,
    pub available_at: i64,
}

/// What `QueueDatabase::finish` does to the row a claim holds. Times are Unix
/// milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobUpdate {
    /// Delete the row.
    Ack,
    /// Store `payload`, release the lease, and run again at `available_at`.
    Retry { payload: String, available_at: i64 },
    /// Store `payload`, release the lease, and mark the row failed.
    Fail { payload: String, failed_at: i64 },
}

/// A failed row: the storage id (not the job id, which is in the payload) and the stored payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedRow {
    pub id: String,
    pub payload: String,
}

/// Storage operations behind the `database` queue driver. This crate does not
/// know how they are executed: `nakara-database` provides an SQL
/// implementation with its `queue` feature, and an application can bind its
/// own `QueueDatabaseService` (another ORM or table layout).
///
/// A row has a payload, `available_at`, a lease (`token` and `lease_until`),
/// and a failed mark. A row is claimable when it is not failed,
/// `available_at <= now`, and its lease has expired. `claim` must be atomic
/// across workers: two workers never receive the same row at the same time.
pub trait QueueDatabase: Send + Sync {
    fn insert<'a>(&'a self, target: QueueTarget<'a>, job: NewJob) -> QueueFuture<'a, ()>;

    /// Leases the oldest claimable row to `token` until `lease_until` and
    /// returns its payload, or `None` when nothing is claimable.
    fn claim<'a>(
        &'a self,
        target: QueueTarget<'a>,
        now: i64,
        lease_until: i64,
        token: &'a str,
    ) -> QueueFuture<'a, Option<String>>;

    /// Applies `update` to the row leased to `token`. `false` when no row
    /// holds that token any more, because the lease expired and the job was
    /// handed out again.
    fn finish<'a>(
        &'a self,
        target: QueueTarget<'a>,
        token: &'a str,
        update: JobUpdate,
    ) -> QueueFuture<'a, bool>;

    /// Failed rows, newest first.
    fn failed<'a>(&'a self, target: QueueTarget<'a>) -> QueueFuture<'a, Vec<FailedRow>>;

    /// Moves the failed row `id` back to ready with a new payload. `false`
    /// when it is no longer failed.
    fn revive<'a>(
        &'a self,
        target: QueueTarget<'a>,
        id: &'a str,
        payload: String,
        available_at: i64,
    ) -> QueueFuture<'a, bool>;

    fn stats<'a>(&'a self, target: QueueTarget<'a>, now: i64) -> QueueFuture<'a, QueueStats>;
}

/// The `QueueDatabase` the `database` driver uses. `DatabaseProvider` binds it
/// with the `queue` feature of `nakara-database`; bind your own to replace it.
#[derive(Clone)]
pub struct QueueDatabaseService(pub Arc<dyn QueueDatabase>);

/// Built-in `database` queue (`QueueConnectionConfig::Database`). It owns the
/// queue rules (leases, retry times, failed list) and delegates every query
/// to the `QueueDatabase` in the container. Shared between processes, so
/// `queue:work` can run in another process than the one that dispatched.
pub struct DatabaseQueue {
    database: Arc<dyn QueueDatabase>,
    connection: Option<String>,
    table: String,
}

impl DatabaseQueue {
    pub fn new(
        database: Arc<dyn QueueDatabase>,
        connection: Option<String>,
        table: impl Into<String>,
    ) -> Self {
        Self {
            database,
            connection,
            table: table.into(),
        }
    }

    pub(crate) fn factory(
        ctx: &ConnectionContext<'_>,
    ) -> std::result::Result<Arc<dyn Queue>, String> {
        let QueueConnectionConfig::Database(config) = ctx.config() else {
            return Err("expected a database queue config".into());
        };
        let table = config.table_name()?;
        let connection = config.connection_name()?.map(str::to_owned);
        let service = ctx.container().get::<QueueDatabaseService>().ok_or(
            "needs a QueueDatabaseService in the container; enable the `queue` feature of the database crate or bind your own",
        )?;
        Ok(Arc::new(Self::new(service.0.clone(), connection, table)))
    }

    fn target(&self) -> QueueTarget<'_> {
        QueueTarget {
            connection: self.connection.as_deref(),
            table: &self.table,
        }
    }
}

fn now() -> i64 {
    unix_millis() as i64
}

impl Queue for DatabaseQueue {
    fn push<'a>(&'a self, envelope: &'a Envelope) -> QueueFuture<'a, ()> {
        let payload = serde_json::to_string(envelope);
        Box::pin(async move {
            let job = NewJob {
                payload: payload?,
                available_at: now(),
            };
            self.database.insert(self.target(), job).await
        })
    }

    fn claim<'a>(&'a self, lease: std::time::Duration) -> QueueFuture<'a, Option<Claim>> {
        Box::pin(async move {
            let token = uuid::Uuid::new_v4().to_string();
            let now = now();
            let until = now.saturating_add(lease.as_millis().min(i64::MAX as u128) as i64);
            let raw = self
                .database
                .claim(self.target(), now, until, &token)
                .await?;
            Ok(raw.map(|raw| Claim { token, raw }))
        })
    }

    fn finish<'a>(&'a self, claim: &'a Claim, outcome: Outcome) -> QueueFuture<'a, bool> {
        let update = match outcome {
            Outcome::Ack => JobUpdate::Ack,
            Outcome::Retry { raw, due_millis } => JobUpdate::Retry {
                payload: raw,
                available_at: i64::try_from(due_millis).unwrap_or(i64::MAX),
            },
            Outcome::Fail(raw) => JobUpdate::Fail {
                payload: raw,
                failed_at: now(),
            },
        };
        Box::pin(async move {
            self.database
                .finish(self.target(), &claim.token, update)
                .await
        })
    }

    fn failed<'a>(&'a self) -> QueueFuture<'a, Vec<FailedJob>> {
        Box::pin(async move {
            let rows = self.database.failed(self.target()).await?;
            Ok(rows.iter().map(|row| failed_job(&row.payload)).collect())
        })
    }

    fn retry<'a>(&'a self, id: Option<&'a str>) -> QueueFuture<'a, usize> {
        Box::pin(async move {
            let mut retried = 0;
            for row in self.database.failed(self.target()).await? {
                let Ok(mut job) = serde_json::from_str::<Envelope>(&row.payload) else {
                    continue;
                };
                if !id.is_none_or(|id| id == job.id) {
                    continue;
                }
                job.attempts = 0;
                job.last_error = None;
                let Ok(fresh) = serde_json::to_string(&job) else {
                    continue;
                };
                if self
                    .database
                    .revive(self.target(), &row.id, fresh, now())
                    .await?
                {
                    retried += 1;
                }
            }
            Ok(retried)
        })
    }

    fn stats(&self) -> QueueFuture<'_, QueueStats> {
        Box::pin(async move { self.database.stats(self.target(), now()).await })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/driver/database.rs"]
mod tests;
