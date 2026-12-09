use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use nakara_core::{Container, CorrelationId};

use crate::CronExpression;

pub type ScheduleFuture<'a> = Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + 'a>>;

/// Application/package task executed by the scheduler.
pub trait ScheduledTask: Send + Sync + 'static {
    fn name(&self) -> &'static str;
    fn run<'a>(&'a self, context: ScheduleContext<'a>) -> ScheduleFuture<'a>;
}

/// Values supplied to one scheduled occurrence.
#[derive(Clone, Copy)]
pub struct ScheduleContext<'a> {
    pub container: &'a Container,
    pub task: &'static str,
    pub scheduled_at: DateTime<Utc>,
    pub started_at: DateTime<Utc>,
    pub correlation_id: &'a CorrelationId,
}

impl ScheduleContext<'_> {
    pub fn resolve<T: Send + Sync + 'static>(&self) -> nakara_core::Result<Arc<T>> {
        self.container.resolve()
    }
}

/// One task plus when and how it runs. Defaults to every minute, inherited
/// application timezone, overlap allowed, and every scheduler process.
#[derive(Clone)]
pub struct Schedule {
    pub(crate) task: Arc<dyn ScheduledTask>,
    pub(crate) expression: String,
    pub(crate) timezone: Option<String>,
    pub(crate) overlap: bool,
    pub(crate) one_server: bool,
    pub(crate) catch_up: Option<Duration>,
    pub(crate) timeout: Option<Duration>,
}

impl std::fmt::Debug for Schedule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Schedule")
            .field("task", &self.task.name())
            .field("expression", &self.expression)
            .field("timezone", &self.timezone)
            .field("without_overlapping", &self.overlap)
            .field("on_one_server", &self.one_server)
            .field("catch_up", &self.catch_up)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl Schedule {
    pub fn new(task: impl ScheduledTask) -> Self {
        Self {
            task: Arc::new(task),
            expression: "* * * * *".into(),
            timezone: None,
            overlap: false,
            one_server: false,
            catch_up: None,
            timeout: None,
        }
    }

    pub fn cron(mut self, expression: impl Into<String>) -> Self {
        self.expression = expression.into();
        self
    }

    pub fn every_minute(self) -> Self {
        self.cron("* * * * *")
    }

    pub fn hourly(self) -> Self {
        self.cron("0 * * * *")
    }

    /// Runs every day at local `HH:MM`. Invalid values fail module startup.
    pub fn daily_at(self, time: &str) -> Self {
        let expression = time.split_once(':').map_or_else(
            || format!("INVALID:{time}"),
            |(hour, minute)| format!("{minute} {hour} * * *"),
        );
        self.cron(expression)
    }

    /// Overrides the application default with an IANA timezone.
    pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.timezone = Some(timezone.into());
        self
    }

    pub fn without_overlapping(mut self) -> Self {
        self.overlap = true;
        self
    }

    pub fn on_one_server(mut self) -> Self {
        self.one_server = true;
        self
    }

    /// Replays ticks missed while one `schedule:work` process was stalled,
    /// up to `max_age`. Restarts still begin at the current minute.
    pub fn catch_up(mut self, max_age: Duration) -> Self {
        self.catch_up = Some(max_age);
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

pub(crate) struct ResolvedSchedule {
    pub task: Arc<dyn ScheduledTask>,
    pub expression: CronExpression,
    pub timezone: Tz,
    pub overlap: bool,
    pub one_server: bool,
    pub catch_up: Option<Duration>,
    pub timeout: Option<Duration>,
}

impl ResolvedSchedule {
    pub fn resolve(schedule: Schedule, default_timezone: Tz) -> Result<Self, String> {
        let name = schedule.task.name();
        if name.is_empty()
            || name.len() > 128
            || !name.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
            })
        {
            return Err(format!(
                "task name `{name}` must be 1-128 characters of a-z, 0-9, ., _ or -"
            ));
        }
        let expression = schedule
            .expression
            .parse()
            .map_err(|error| format!("task `{name}` cron: {error}"))?;
        let timezone = match schedule.timezone {
            Some(timezone) => timezone.parse().map_err(|_| {
                format!("task `{name}` timezone `{timezone}` is not a valid IANA timezone")
            })?,
            None => default_timezone,
        };
        if schedule
            .catch_up
            .is_some_and(|age| age < Duration::from_secs(60))
        {
            return Err(format!(
                "task `{name}` catch_up must be at least 60 seconds"
            ));
        }
        if schedule.timeout == Some(Duration::ZERO) {
            return Err(format!("task `{name}` timeout must be greater than zero"));
        }
        Ok(Self {
            task: schedule.task,
            expression,
            timezone,
            overlap: schedule.overlap,
            one_server: schedule.one_server,
            catch_up: schedule.catch_up,
            timeout: schedule.timeout,
        })
    }

    pub fn name(&self) -> &'static str {
        self.task.name()
    }

    pub fn due(&self, instant: DateTime<Utc>) -> bool {
        self.expression.matches(instant, self.timezone)
    }
}
#[cfg(test)]
#[path = "../tests/unit/task.rs"]
mod tests;
