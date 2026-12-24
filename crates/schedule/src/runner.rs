use std::{collections::HashSet, future::Future, pin::Pin, sync::Arc, time::Duration};

use chrono::{DateTime, Duration as ChronoDuration, Timelike, Utc};
use chrono_tz::Tz;
use nakara_core::{Configuration, Container, CorrelationId, EventBus, telemetry::redact_text};
use sha2::{Digest, Sha256};
use tokio::sync::{oneshot, watch};
use tracing::Instrument;

use crate::{
    FailureKind, ScheduleConfig, ScheduleContext, ScheduleEvent, ScheduledRun, SkipReason,
    store::{Lease, ScheduleStore},
    task::ResolvedSchedule,
};

pub const TASK_EVENTS: &str = "nakara_schedule::task";

/// Result of one task occurrence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OccurrenceResult {
    pub task: &'static str,
    pub scheduled_at: DateTime<Utc>,
    pub correlation_id: CorrelationId,
    pub outcome: OccurrenceOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OccurrenceOutcome {
    Completed,
    Failed(String),
    TimedOut,
    Panicked,
    OverlapSkipped,
    NotLeader,
}

impl OccurrenceOutcome {
    pub fn failed(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::TimedOut | Self::Panicked)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub occurrences: Vec<OccurrenceResult>,
}

impl TickReport {
    pub fn failed(&self) -> bool {
        self.occurrences
            .iter()
            .any(|result| result.outcome.failed())
    }
}

pub type ClockFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

/// UTC clock used by `schedule:work`. Applications normally use
/// `SystemScheduleClock`; tests can inject a deterministic clock.
pub trait ScheduleClock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
    fn sleep_until(&self, instant: DateTime<Utc>) -> ClockFuture<'_>;
}

#[derive(Default)]
pub struct SystemScheduleClock;

impl ScheduleClock for SystemScheduleClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }

    fn sleep_until(&self, instant: DateTime<Utc>) -> ClockFuture<'_> {
        let duration = (instant - Utc::now()).to_std().unwrap_or(Duration::ZERO);
        Box::pin(tokio::time::sleep(duration))
    }
}

/// Validated schedules plus one coordination store and application
/// container. Bound by `ScheduleProvider`.
#[derive(Clone)]
pub struct ScheduleManager {
    schedules: Arc<Vec<Arc<ResolvedSchedule>>>,
    store: Arc<dyn ScheduleStore>,
    container: Container,
    lease_ttl: Duration,
    occurrence_ttl: Duration,
    store_name: String,
    clock: Arc<dyn ScheduleClock>,
    events: EventBus<ScheduleEvent>,
}

impl ScheduleManager {
    /// Builds a validated manager from explicit definitions and a store.
    /// `default_timezone` applies to tasks without their own; the
    /// application's is `ApplicationConfig::timezone_value`. Applications
    /// normally let `ScheduleProvider` call this; it is public for embedding
    /// and custom process kernels.
    pub fn from_parts(
        definitions: Vec<crate::Schedule>,
        default_timezone: Tz,
        config: &ScheduleConfig,
        store: Arc<dyn ScheduleStore>,
        container: Container,
    ) -> Result<Self, String> {
        Self::from_parts_with_clock(
            definitions,
            default_timezone,
            config,
            store,
            container,
            Arc::new(SystemScheduleClock),
        )
    }

    pub fn from_parts_with_clock(
        definitions: Vec<crate::Schedule>,
        default_timezone: Tz,
        config: &ScheduleConfig,
        store: Arc<dyn ScheduleStore>,
        container: Container,
        clock: Arc<dyn ScheduleClock>,
    ) -> Result<Self, String> {
        config.validate()?;
        let lease_ttl = config.lease_ttl()?;
        let occurrence_ttl = config.occurrence_ttl()?;
        let mut names = HashSet::new();
        let mut schedules = Vec::with_capacity(definitions.len());
        for definition in definitions {
            let schedule = ResolvedSchedule::resolve(definition, default_timezone)?;
            if !names.insert(schedule.name()) {
                return Err(format!(
                    "scheduled task `{}` registered twice",
                    schedule.name()
                ));
            }
            if schedule.one_server && !store.distributed() {
                return Err(format!(
                    "task `{}` uses on_one_server but schedule store `{}` is not distributed",
                    schedule.name(),
                    config.store_name()?
                ));
            }
            if schedule.one_server
                && schedule
                    .catch_up
                    .is_some_and(|window| window >= occurrence_ttl)
            {
                return Err(format!(
                    "task `{}` catch_up must be shorter than occurrence claim retention",
                    schedule.name()
                ));
            }
            schedules.push(Arc::new(schedule));
        }
        schedules.sort_by_key(|schedule| schedule.name());
        let events = EventBus::new();
        events.set_enabled(config.events_enabled()?);
        Ok(Self {
            schedules: Arc::new(schedules),
            store,
            container,
            lease_ttl,
            occurrence_ttl,
            store_name: config.store_name()?.to_owned(),
            clock,
            events,
        })
    }

    /// Listeners of the `ScheduleEvent`s of every task. Delivery is on only
    /// when `ScheduleConfig::events` is `true`.
    pub fn events(&self) -> &EventBus<ScheduleEvent> {
        &self.events
    }

    pub fn store_name(&self) -> &str {
        &self.store_name
    }

    pub fn schedules(&self) -> impl Iterator<Item = ScheduleInfo<'_>> {
        self.schedules.iter().map(|schedule| ScheduleInfo {
            name: schedule.name(),
            expression: schedule.expression.as_str(),
            timezone: schedule.timezone.name(),
            without_overlapping: schedule.overlap,
            on_one_server: schedule.one_server,
            catch_up: schedule.catch_up,
            timeout: schedule.timeout,
        })
    }

    /// Runs every task due at minute-aligned UTC `scheduled_at`.
    pub async fn run_tick(&self, scheduled_at: DateTime<Utc>) -> anyhow::Result<TickReport> {
        self.run_filtered(scheduled_at, |_| true).await
    }

    /// Runs a missed tick: only tasks whose catch-up window still includes
    /// it. Current ticks use `run_tick` and do not need catch-up enabled.
    pub async fn run_missed_tick(
        &self,
        scheduled_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> anyhow::Result<TickReport> {
        let age = (now - scheduled_at).to_std().unwrap_or(Duration::ZERO);
        self.run_filtered(scheduled_at, |schedule| {
            schedule.catch_up.is_some_and(|window| age <= window)
        })
        .await
    }

    /// Runs ticks until `shutdown` completes. Startup evaluates only the
    /// current minute. After an in-process stall, current tasks run and
    /// older ticks are considered only within each task's bounded catch-up
    /// window.
    pub async fn work_until(&self, shutdown: impl Future<Output = ()>) -> anyhow::Result<()> {
        tokio::pin!(shutdown);
        let mut last = floor_minute(self.clock.now());
        let startup = self.run_tick(last);
        tokio::pin!(startup);
        tokio::select! {
            result = &mut startup => { result?; }
            _ = shutdown.as_mut() => {
                // Stop new ticks, but let every task in this tick settle.
                startup.await?;
                return Ok(());
            }
        }
        loop {
            let next = last + ChronoDuration::minutes(1);
            tokio::select! {
                biased;
                _ = shutdown.as_mut() => return Ok(()),
                _ = self.clock.sleep_until(next) => {}
            }
            let current = floor_minute(self.clock.now());
            let (ticks, skipped) = self.catch_up_ticks(last, current);
            if skipped > 0 {
                tracing::warn!(
                    target: TASK_EVENTS,
                    skipped_ticks = skipped,
                    "scheduler skipped ticks outside every catch-up window"
                );
            }
            for tick in ticks {
                let run = async {
                    if tick == current {
                        self.run_tick(tick).await
                    } else {
                        self.run_missed_tick(tick, current).await
                    }
                };
                tokio::pin!(run);
                tokio::select! {
                    result = &mut run => { result?; }
                    _ = shutdown.as_mut() => {
                        // A signal stops new occurrences, not in-flight ones.
                        run.await?;
                        return Ok(());
                    }
                }
            }
            last = current;
        }
    }

    pub(crate) fn catch_up_ticks(
        &self,
        previous: DateTime<Utc>,
        current: DateTime<Utc>,
    ) -> (Vec<DateTime<Utc>>, u64) {
        if current <= previous {
            return (Vec::new(), 0);
        }
        let max_age = self
            .schedules
            .iter()
            .filter_map(|schedule| schedule.catch_up)
            .max()
            .unwrap_or(Duration::ZERO);
        let earliest =
            current - ChronoDuration::from_std(max_age).unwrap_or_else(|_| ChronoDuration::zero());
        let first_available = previous + ChronoDuration::minutes(1);
        let first = if max_age.is_zero() {
            current
        } else {
            first_available.max(earliest)
        };
        let skipped = ((first - first_available).num_minutes()).max(0) as u64;
        (
            ticks_between(first - ChronoDuration::minutes(1), current),
            skipped,
        )
    }

    async fn run_filtered(
        &self,
        scheduled_at: DateTime<Utc>,
        include: impl Fn(&ResolvedSchedule) -> bool,
    ) -> anyhow::Result<TickReport> {
        if scheduled_at.second() != 0 || scheduled_at.nanosecond() != 0 {
            anyhow::bail!("scheduled time must be aligned to a UTC minute");
        }
        let due: Vec<_> = self
            .schedules
            .iter()
            .filter(|schedule| include(schedule) && schedule.due(scheduled_at))
            .cloned()
            .collect();
        let mut tasks = tokio::task::JoinSet::new();
        for schedule in due {
            let manager = self.clone();
            tasks.spawn(async move { manager.run_one(schedule, scheduled_at).await });
        }
        let mut occurrences = Vec::new();
        while let Some(result) = tasks.join_next().await {
            match result {
                Ok(result) => occurrences.push(result),
                // `run_one` contains task panics; only a bug in the runner
                // itself reaches this branch.
                Err(error) => return Err(anyhow::anyhow!("scheduler runner task failed: {error}")),
            }
        }
        occurrences.sort_by_key(|result| result.task);
        Ok(TickReport { occurrences })
    }

    async fn run_one(
        &self,
        schedule: Arc<ResolvedSchedule>,
        scheduled_at: DateTime<Utc>,
    ) -> OccurrenceResult {
        let correlation = CorrelationId::new();
        let owner = correlation.to_string();
        let task_name = schedule.name();
        let task_hash = format!("{:x}", Sha256::digest(task_name.as_bytes()));
        let occurrence_key = format!("occurrence:{task_hash}:{}", scheduled_at.timestamp() / 60);
        let overlap_key = format!("overlap:{task_hash}");

        if schedule.one_server {
            match self
                .store
                .claim_occurrence(&occurrence_key, &owner, self.occurrence_ttl)
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    self.event(&schedule, scheduled_at, &correlation, 0, "not_leader", None);
                    return OccurrenceResult {
                        task: task_name,
                        scheduled_at,
                        correlation_id: correlation,
                        outcome: OccurrenceOutcome::NotLeader,
                    };
                }
                Err(error) => {
                    return self.failed_result(
                        &schedule,
                        scheduled_at,
                        correlation,
                        format!("could not claim occurrence: {error}"),
                    );
                }
            }
        }

        let lease = if schedule.overlap {
            match self
                .store
                .acquire_lease(&overlap_key, &owner, self.lease_ttl)
                .await
            {
                Ok(true) => Some(Lease::new(
                    self.store.clone(),
                    overlap_key,
                    owner,
                    self.lease_ttl,
                )),
                Ok(false) => {
                    self.event(
                        &schedule,
                        scheduled_at,
                        &correlation,
                        0,
                        "overlap_skipped",
                        None,
                    );
                    return OccurrenceResult {
                        task: task_name,
                        scheduled_at,
                        correlation_id: correlation,
                        outcome: OccurrenceOutcome::OverlapSkipped,
                    };
                }
                Err(error) => {
                    return self.failed_result(
                        &schedule,
                        scheduled_at,
                        correlation,
                        format!("could not acquire overlap lease: {error}"),
                    );
                }
            }
        } else {
            None
        };

        let started_at = self.clock.now();
        let started = std::time::Instant::now();
        let safe_task = redact_text(task_name);
        self.events.emit_with(|| {
            ScheduleEvent::Starting(Self::run_info(
                &schedule,
                &safe_task,
                scheduled_at,
                &correlation,
            ))
        });
        let span = tracing::info_span!(
            target: TASK_EVENTS,
            "schedule.task",
            correlation_id = %correlation,
            task = %safe_task,
            scheduled_at = %scheduled_at.to_rfc3339(),
            timezone = schedule.timezone.name(),
        );
        let task = schedule.task.clone();
        let container = self.container.clone();
        let context_id = correlation.clone();
        let task_handle = tokio::spawn(
            correlation.clone().scope(
                async move {
                    container
                        .scoped(task.run(ScheduleContext {
                            container: &container,
                            task: task.name(),
                            scheduled_at,
                            started_at,
                            correlation_id: &context_id,
                        }))
                        .await
                }
                .instrument(span),
            ),
        );

        let result = self
            .wait_for_task(task_handle, schedule.timeout, lease.as_ref())
            .await;
        if let Some(lease) = lease
            && let Err(error) = lease.release().await
        {
            tracing::warn!(
                target: TASK_EVENTS,
                correlation_id = %correlation,
                task = %safe_task,
                error = %redact_text(&error.to_string()),
                "could not release scheduler overlap lease"
            );
        }
        let duration_ms = started.elapsed().as_millis() as u64;
        let outcome = match result {
            WaitResult::Completed(Ok(())) => {
                self.event(
                    &schedule,
                    scheduled_at,
                    &correlation,
                    duration_ms,
                    "completed",
                    None,
                );
                OccurrenceOutcome::Completed
            }
            WaitResult::Completed(Err(error)) => {
                let error = redact_text(&error.to_string());
                self.event(
                    &schedule,
                    scheduled_at,
                    &correlation,
                    duration_ms,
                    "failed",
                    Some(&error),
                );
                OccurrenceOutcome::Failed(error)
            }
            WaitResult::TimedOut => {
                self.event(
                    &schedule,
                    scheduled_at,
                    &correlation,
                    duration_ms,
                    "timed_out",
                    None,
                );
                OccurrenceOutcome::TimedOut
            }
            WaitResult::Panicked => {
                self.event(
                    &schedule,
                    scheduled_at,
                    &correlation,
                    duration_ms,
                    "panicked",
                    None,
                );
                OccurrenceOutcome::Panicked
            }
            WaitResult::LeaseLost(error) => {
                let error = redact_text(&error);
                self.event(
                    &schedule,
                    scheduled_at,
                    &correlation,
                    duration_ms,
                    "lease_lost",
                    Some(&error),
                );
                OccurrenceOutcome::Failed(error)
            }
        };
        OccurrenceResult {
            task: task_name,
            scheduled_at,
            correlation_id: correlation,
            outcome,
        }
    }

    async fn wait_for_task(
        &self,
        mut task: tokio::task::JoinHandle<anyhow::Result<()>>,
        timeout: Option<Duration>,
        lease: Option<&Lease>,
    ) -> WaitResult {
        let (stop_tx, stop_rx) = watch::channel(false);
        let (lost_tx, mut lost_rx) = oneshot::channel();
        let renewal = lease.map(|lease| {
            let store = lease.store.clone();
            let key = lease.key.clone();
            let owner = lease.owner.clone();
            let ttl = lease.ttl;
            tokio::spawn(async move {
                renew_loop(store, key, owner, ttl, stop_rx, lost_tx).await;
            })
        });

        enum Waiting {
            Joined(Result<anyhow::Result<()>, tokio::task::JoinError>),
            TimedOut,
            LeaseLost(String),
        }

        let waiting = match (renewal.is_some(), timeout) {
            (true, Some(timeout)) => tokio::select! {
                result = tokio::time::timeout(timeout, &mut task) => match result {
                    Ok(result) => Waiting::Joined(result),
                    Err(_) => Waiting::TimedOut,
                },
                lost = &mut lost_rx => Waiting::LeaseLost(
                    lost.unwrap_or_else(|_| "overlap lease renewal stopped".into())
                ),
            },
            (true, None) => tokio::select! {
                result = &mut task => Waiting::Joined(result),
                lost = &mut lost_rx => Waiting::LeaseLost(
                    lost.unwrap_or_else(|_| "overlap lease renewal stopped".into())
                ),
            },
            (false, Some(timeout)) => match tokio::time::timeout(timeout, &mut task).await {
                Ok(result) => Waiting::Joined(result),
                Err(_) => Waiting::TimedOut,
            },
            (false, None) => Waiting::Joined((&mut task).await),
        };
        let result = match waiting {
            Waiting::Joined(result) => joined(result),
            Waiting::TimedOut => {
                task.abort();
                let _ = task.await;
                WaitResult::TimedOut
            }
            Waiting::LeaseLost(error) => {
                task.abort();
                let _ = task.await;
                WaitResult::LeaseLost(error)
            }
        };
        let _ = stop_tx.send(true);
        if let Some(renewal) = renewal {
            let _ = renewal.await;
        }
        result
    }

    fn failed_result(
        &self,
        schedule: &ResolvedSchedule,
        scheduled_at: DateTime<Utc>,
        correlation: CorrelationId,
        error: String,
    ) -> OccurrenceResult {
        let error = redact_text(&error);
        self.event(
            schedule,
            scheduled_at,
            &correlation,
            0,
            "failed",
            Some(&error),
        );
        OccurrenceResult {
            task: schedule.name(),
            scheduled_at,
            correlation_id: correlation,
            outcome: OccurrenceOutcome::Failed(error),
        }
    }

    fn run_info(
        schedule: &ResolvedSchedule,
        safe_task: &str,
        scheduled_at: DateTime<Utc>,
        correlation: &CorrelationId,
    ) -> ScheduledRun {
        ScheduledRun {
            task: safe_task.to_owned(),
            scheduled_at,
            timezone: schedule.timezone.name().to_owned(),
            correlation_id: correlation.clone(),
        }
    }

    fn event(
        &self,
        schedule: &ResolvedSchedule,
        scheduled_at: DateTime<Utc>,
        correlation: &CorrelationId,
        duration_ms: u64,
        outcome: &'static str,
        error: Option<&str>,
    ) {
        let delay_ms = (self.clock.now() - scheduled_at).num_milliseconds().max(0) as u64;
        let task = redact_text(schedule.name());
        self.events.emit_with(|| {
            let run = Self::run_info(schedule, &task, scheduled_at, correlation);
            let duration = Duration::from_millis(duration_ms);
            let delay = Duration::from_millis(delay_ms);
            let failed = |kind| ScheduleEvent::Failed {
                run: run.clone(),
                kind,
                duration,
                delay,
                error: error.map(str::to_owned),
            };
            match outcome {
                "completed" => ScheduleEvent::Finished {
                    run: run.clone(),
                    duration,
                    delay,
                },
                "not_leader" => ScheduleEvent::Skipped {
                    run: run.clone(),
                    reason: SkipReason::NotLeader,
                },
                "overlap_skipped" => ScheduleEvent::Skipped {
                    run: run.clone(),
                    reason: SkipReason::Overlap,
                },
                "timed_out" => failed(FailureKind::TimedOut),
                "panicked" => failed(FailureKind::Panicked),
                "lease_lost" => failed(FailureKind::LeaseLost),
                _ => failed(FailureKind::Error),
            }
        });
        match error {
            Some(error) => tracing::error!(
                target: TASK_EVENTS,
                correlation_id = %correlation,
                task = %task,
                scheduled_at = %scheduled_at.to_rfc3339(),
                timezone = schedule.timezone.name(),
                delay_ms,
                duration_ms,
                outcome,
                error,
                "scheduled task finished"
            ),
            None => tracing::info!(
                target: TASK_EVENTS,
                correlation_id = %correlation,
                task = %task,
                scheduled_at = %scheduled_at.to_rfc3339(),
                timezone = schedule.timezone.name(),
                delay_ms,
                duration_ms,
                outcome,
                "scheduled task finished"
            ),
        }
    }
}

/// Public information shown by `schedule:list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduleInfo<'a> {
    pub name: &'static str,
    pub expression: &'a str,
    pub timezone: &'a str,
    pub without_overlapping: bool,
    pub on_one_server: bool,
    pub catch_up: Option<Duration>,
    pub timeout: Option<Duration>,
}

enum WaitResult {
    Completed(anyhow::Result<()>),
    TimedOut,
    Panicked,
    LeaseLost(String),
}

fn joined(result: Result<anyhow::Result<()>, tokio::task::JoinError>) -> WaitResult {
    match result {
        Ok(result) => WaitResult::Completed(result),
        Err(error) if error.is_panic() => WaitResult::Panicked,
        Err(error) => WaitResult::Completed(Err(anyhow::anyhow!(error))),
    }
}

async fn renew_loop(
    store: Arc<dyn ScheduleStore>,
    key: String,
    owner: String,
    ttl: Duration,
    mut stop: watch::Receiver<bool>,
    lost: oneshot::Sender<String>,
) {
    let every = ttl / 3;
    loop {
        tokio::select! {
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    return;
                }
            }
            _ = tokio::time::sleep(every) => {
                match store.renew_lease(&key, &owner, ttl).await {
                    Ok(true) => {}
                    Ok(false) => {
                        let _ = lost.send("overlap lease was lost".into());
                        return;
                    }
                    Err(error) => {
                        let _ = lost.send(format!("could not renew overlap lease: {error}"));
                        return;
                    }
                }
            }
        }
    }
}

pub fn floor_minute(value: DateTime<Utc>) -> DateTime<Utc> {
    value
        .with_second(0)
        .and_then(|value| value.with_nanosecond(0))
        .expect("zero second and nanosecond are valid")
}

pub(crate) fn ticks_between(previous: DateTime<Utc>, current: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let mut tick = previous + ChronoDuration::minutes(1);
    let mut ticks = Vec::new();
    while tick <= current {
        ticks.push(tick);
        tick += ChronoDuration::minutes(1);
    }
    ticks
}
#[cfg(test)]
#[path = "../tests/unit/runner.rs"]
mod tests;
