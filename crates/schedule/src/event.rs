//! Scheduled task events for listeners registered by the application.
//!
//! Register listeners with `ScheduleProvider::listen`, or with
//! `ScheduleManager::events().listen(..)`. Events are delivered only when
//! `ScheduleConfig::events` is `true` (`SCHEDULE_EVENTS`). They run in the
//! scheduler task that ran the occurrence, so keep listeners short.
//!
//! Like the `nakara_schedule::task` log events, they carry the redacted task
//! name and a redacted error message, never the task's internals.

use std::time::Duration;

use chrono::{DateTime, Utc};
use nakara_core::CorrelationId;

/// Identifies one occurrence of one task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledRun {
    pub task: String,
    /// The minute the task was due, in UTC.
    pub scheduled_at: DateTime<Utc>,
    pub timezone: String,
    pub correlation_id: CorrelationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The previous run still holds the `without_overlapping` lease.
    Overlap,
    /// Another server claimed this occurrence (`on_one_server`).
    NotLeader,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// The task returned an error, or the runner could not claim it.
    Error,
    TimedOut,
    Panicked,
    /// The overlap lease could not be renewed while the task ran.
    LeaseLost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduleEvent {
    /// The task is about to run.
    Starting(ScheduledRun),
    /// The task returned `Ok`. `delay` is how late it started after
    /// `scheduled_at`.
    Finished {
        run: ScheduledRun,
        duration: Duration,
        delay: Duration,
    },
    Failed {
        run: ScheduledRun,
        kind: FailureKind,
        duration: Duration,
        delay: Duration,
        /// Redacted message; `None` for a timeout or a panic.
        error: Option<String>,
    },
    /// The task did not run this minute.
    Skipped {
        run: ScheduledRun,
        reason: SkipReason,
    },
}

impl ScheduleEvent {
    pub fn run(&self) -> &ScheduledRun {
        match self {
            Self::Starting(run)
            | Self::Finished { run, .. }
            | Self::Failed { run, .. }
            | Self::Skipped { run, .. } => run,
        }
    }
}
