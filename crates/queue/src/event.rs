//! Job events for listeners registered by the application.
//!
//! Register listeners with `QueueProvider::listen`, or with
//! `Worker::events().listen(..)` on a worker you build yourself. Events are
//! delivered only when `QueueConfig::events` is `true` (`QUEUE_EVENTS`). They
//! run in the worker task, so keep listeners short.
//!
//! Like the `nakara_queue::job` log events, they never carry payloads or
//! error sources. `job` and `id` pass through the framework's redaction, and
//! `error_message` is the operator-safe `JobError::message`.

use std::time::Duration;

use nakara_core::CorrelationId;

/// Identifies one attempt of one job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobAttempt {
    pub connection: String,
    /// Handler name.
    pub job: String,
    pub id: String,
    /// 1 for the first run.
    pub attempt: u32,
    pub max_attempts: u32,
    pub correlation_id: CorrelationId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobEvent {
    /// A worker claimed the job and is about to run its handler.
    Processing(JobAttempt),
    /// The handler returned `Ok`.
    Processed { job: JobAttempt, duration: Duration },
    /// The attempt failed and the job will run again after `retry_in`.
    Retrying {
        job: JobAttempt,
        duration: Duration,
        retry_in: Duration,
        error_code: String,
        error_message: String,
    },
    /// The last attempt failed; the job moved to the failed list. A timeout
    /// has `error_code` `job_timed_out`.
    Failed {
        job: JobAttempt,
        duration: Duration,
        error_code: String,
        error_message: String,
    },
    /// The lease expired before the outcome was stored, so the job may run
    /// again on another worker.
    LeaseLost(JobAttempt),
    /// A stored entry was not a job and moved to the failed list.
    Unreadable {
        connection: String,
        bytes: usize,
        correlation_id: CorrelationId,
    },
}

impl JobEvent {
    pub fn connection(&self) -> &str {
        match self {
            Self::Processing(job) | Self::LeaseLost(job) => &job.connection,
            Self::Processed { job, .. } | Self::Retrying { job, .. } | Self::Failed { job, .. } => {
                &job.connection
            }
            Self::Unreadable { connection, .. } => connection,
        }
    }
}
