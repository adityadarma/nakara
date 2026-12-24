//! Configurable job queues:
//!
//! - `JobHandler`: an application/package job returned by its `JobSource`;
//! - `Queue`: the backend contract (push, claim, finish, failed, retry);
//! - `QueueConfig` (`src/config/queue.rs`): the `default` connection and
//!   named `connections`, each with its own driver;
//! - built-in drivers `sync` (in-process), `database` (a table through
//!   `QueueDatabaseService`, which `nakara-database` provides with its `queue`
//!   feature or an application binds with another ORM), and `redis` (feature
//!   `redis`, which depends on the `redis` library only); any other backend implements `Queue`
//!   and is registered with `QueueProvider::extend`;
//! - `Worker`: runs jobs from any `Queue` with timeouts, retries with
//!   backoff, and graceful shutdown, and logs one structured event per
//!   attempt (target `nakara_queue::job`);
//! - `QueueStats`: ready, delayed, leased, and failed counts with the same
//!   meaning for every backend (`queue:stats`);
//! - `QueueProvider` binds a `QueueManager`; `queue:*` commands use it.
//!
//! Of the framework this crate depends only on `nakara-core`.

pub mod commands;
mod config;
pub mod driver;
mod error;
mod event;
mod manager;
mod module;
#[cfg(feature = "scaffold")]
pub mod scaffold;
mod worker;

use std::{future::Future, pin::Pin, time::Duration};

use anyhow::Result;
use nakara_core::{Container, CorrelationId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use commands::queue_commands;
pub use config::{DatabaseQueueConfig, QueueConfig, QueueConnectionConfig, RedisQueueConfig};
#[cfg(feature = "redis")]
pub use driver::RedisQueue;
pub use driver::{
    DatabaseQueue, FailedRow, JobUpdate, MemoryQueue, NewJob, QueueDatabase, QueueDatabaseService,
    QueueTarget,
};
pub use error::{JobError, MAX_JOB_ERROR_CODE, MAX_JOB_ERROR_MESSAGE};
pub use event::{JobAttempt, JobEvent};
pub use manager::{ConnectionContext, QueueFactory, QueueManager, QueueManagerBuilder};
pub use module::{JobSource, QueueProvider};
pub use worker::{JOB_EVENTS, Worker};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub id: String,
    pub name: String,
    /// Request/job correlation propagated across dispatches. Old stored
    /// envelopes receive a new ID when first read, then keep it on retry.
    #[serde(default)]
    pub correlation_id: CorrelationId,
    pub payload: Value,
    pub attempts: u32,
    pub max_attempts: u32,
    /// Error from the latest failed attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Operator-safe entry in the failed list. A readable job has its JSON
/// payload recursively redacted; the backend keeps the original raw entry
/// internally so `retry` remains exact. An unreadable entry exposes only
/// its byte count, never its contents.
#[derive(Debug, Clone, PartialEq)]
pub enum FailedJob {
    Job(Envelope),
    Unreadable { bytes: usize },
}

pub(crate) fn failed_job(raw: &str) -> FailedJob {
    match serde_json::from_str::<Envelope>(raw) {
        Ok(mut job) => {
            job.id = nakara_core::telemetry::redact_text(&job.id);
            job.name = nakara_core::telemetry::redact_text(&job.name);
            job.payload = nakara_core::telemetry::redact_json(&job.payload);
            job.last_error = job
                .last_error
                .map(|error| nakara_core::telemetry::redact_text(&error));
            FailedJob::Job(job)
        }
        Err(_) => FailedJob::Unreadable { bytes: raw.len() },
    }
}

pub type JobFuture<'a> =
    Pin<Box<dyn Future<Output = std::result::Result<(), JobError>> + Send + 'a>>;

/// An application/package job handler returned by its `JobSource`.
/// Declare it as `pub struct Name;` and resolve services from `container`,
/// which holds what the modules bound while booting in `ExecutionMode::Worker`.
pub trait JobHandler: Send + Sync {
    fn name(&self) -> &'static str;
    /// Delivery is at-least-once: a job can run more than once (retries,
    /// expired leases), so implementations must be idempotent.
    fn handle<'a>(&'a self, payload: Value, container: &'a Container) -> JobFuture<'a>;
}

/// Declares a job registry: one `module::Type` per job. It expands to
/// `mod module;` for each entry and to
/// `pub fn all() -> Vec<Arc<dyn JobHandler>>`, so the list is written once.
///
/// ```ignore
/// nakara::queue::jobs![
///     send_report::SendReport,
///     // nakara:items:end
/// ];
/// ```
///
/// `make:job` adds entries above the `nakara:items:end` marker.
#[macro_export]
macro_rules! jobs {
    ($($module:ident :: $job:ident),* $(,)?) => {
        $(mod $module;)*

        /// Every job of this registry, in the order listed.
        pub fn all() -> ::std::vec::Vec<::std::sync::Arc<dyn $crate::JobHandler>> {
            ::std::vec![$(::std::sync::Arc::new($module::$job)),*]
        }
    };
}

pub type QueueFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

/// A job taken from the queue by one worker. `raw` is the stored job
/// (normally a JSON `Envelope`); `token` identifies this claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub token: String,
    pub raw: String,
}

/// What happens to a claimed job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Done; forget it.
    Ack,
    /// Run `raw` again once `due_millis` (Unix milliseconds) has passed.
    Retry { raw: String, due_millis: u64 },
    /// Move `raw` to the failed list.
    Fail(String),
}

/// A queue backend. Built in:
/// `MemoryQueue` and `RedisQueue`. Implement it for other backends and
/// register it with `QueueProvider::extend`. Retries, backoff, timeouts, and
/// shutdown are done by `Worker` the same way for every backend.
pub trait Queue: Send + Sync {
    /// Adds a job, ready to run.
    fn push<'a>(&'a self, envelope: &'a Envelope) -> QueueFuture<'a, ()>;
    /// Takes the next ready job (and jobs whose retry is due) for `lease`.
    /// Until then no other worker gets it; after that it returns to the
    /// queue. `None` when nothing is ready. Must be atomic across workers.
    fn claim<'a>(&'a self, lease: Duration) -> QueueFuture<'a, Option<Claim>>;
    /// Records the outcome. `false` when the lease had already expired, so
    /// the job was handed out again and the outcome is dropped.
    fn finish<'a>(&'a self, claim: &'a Claim, outcome: Outcome) -> QueueFuture<'a, bool>;
    /// Failed jobs, newest first.
    fn failed<'a>(&'a self) -> QueueFuture<'a, Vec<FailedJob>>;
    /// Moves failed jobs back with a fresh attempt count; `None` retries
    /// every readable one. Returns how many moved.
    fn retry<'a>(&'a self, id: Option<&'a str>) -> QueueFuture<'a, usize>;
    /// Called once when a worker starts, for example to migrate old data.
    fn prepare(&self) -> QueueFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    /// Job counts at one moment (see `QueueStats`). Backends that cannot
    /// count keep this default, which fails with `Unsupported`.
    fn stats(&self) -> QueueFuture<'_, QueueStats> {
        Box::pin(async {
            Err(Unsupported {
                operation: "stats",
                reason: "this queue backend does not implement it",
            }
            .into())
        })
    }
}

/// Job counts of one queue connection at one moment. Every backend counts
/// the same way, whenever it last moved jobs between its lists:
///
/// - `ready`: can be claimed now. Includes delayed jobs whose time has come
///   and jobs whose lease expired (their worker stopped or overran), which
///   the next claim hands out again;
/// - `delayed`: waiting for a retry backoff or a later due time;
/// - `leased`: claimed by a worker whose lease has not expired;
/// - `failed`: in the failed list (`queue:failed`).
///
/// Counts only; no job names, payloads, or errors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueStats {
    pub ready: u64,
    pub delayed: u64,
    pub leased: u64,
    pub failed: u64,
}

/// The error a backend returns for an optional operation it does not
/// support. Find it with `error.downcast_ref::<Unsupported>()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub operation: &'static str,
    pub reason: &'static str,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is not supported: {}", self.operation, self.reason)
    }
}

impl std::error::Error for Unsupported {}

/// Builds a job envelope for `Queue::push`.
pub fn envelope<T: Serialize>(name: &str, payload: &T, max_attempts: u32) -> Result<Envelope> {
    Ok(Envelope {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.into(),
        correlation_id: CorrelationId::current_or_new(),
        payload: serde_json::to_value(payload)?,
        attempts: 0,
        max_attempts: max_attempts.max(1),
        last_error: None,
    })
}

/// Pushes job `name` with `payload` to `queue` and returns its id.
pub async fn dispatch<T: Serialize>(
    queue: &(impl Queue + ?Sized),
    name: &str,
    payload: &T,
    max_attempts: u32,
) -> Result<String> {
    let envelope = envelope(name, payload, max_attempts)?;
    queue.push(&envelope).await?;
    Ok(envelope.id)
}

pub(crate) fn unix_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub mod prelude {
    pub use crate::{
        Envelope, FailedJob, JobError, JobHandler, Queue, QueueConfig, QueueManager, QueueProvider,
        QueueStats, Worker, dispatch,
    };
}
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
