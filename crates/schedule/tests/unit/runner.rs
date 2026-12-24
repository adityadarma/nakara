// Compiled as a child module to retain access to crate-private details.
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{
    FailureKind, MemoryScheduleStore, Schedule, ScheduleEvent, ScheduleFuture, ScheduledTask,
    SkipReason,
};

struct Count {
    name: &'static str,
    runs: Arc<AtomicUsize>,
}

impl ScheduledTask for Count {
    fn name(&self) -> &'static str {
        self.name
    }

    fn run<'a>(&'a self, context: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move {
            assert_eq!(
                CorrelationId::current(),
                Some(context.correlation_id.clone())
            );
            self.runs.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

fn build_manager(definitions: Vec<Schedule>) -> ScheduleManager {
    ScheduleManager::from_parts(
        definitions,
        Tz::UTC,
        &ScheduleConfig::default(),
        Arc::new(MemoryScheduleStore::new()),
        Container::new(),
    )
    .unwrap()
}

#[tokio::test]
async fn runs_due_tasks_with_manual_timezones() {
    let jakarta = Arc::new(AtomicUsize::new(0));
    let utc = Arc::new(AtomicUsize::new(0));
    let manager = build_manager(vec![
        Schedule::new(Count {
            name: "jakarta.daily",
            runs: jakarta.clone(),
        })
        .daily_at("07:00")
        .timezone("Asia/Jakarta"),
        Schedule::new(Count {
            name: "utc.daily",
            runs: utc.clone(),
        })
        .daily_at("07:00"),
    ]);
    let at = DateTime::parse_from_rfc3339("2027-01-02T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let report = manager.run_tick(at).await.unwrap();
    assert_eq!(report.occurrences.len(), 1);
    assert_eq!(report.occurrences[0].task, "jakarta.daily");
    assert_eq!(jakarta.load(Ordering::SeqCst), 1);
    assert_eq!(utc.load(Ordering::SeqCst), 0);
}

struct Blocking {
    started: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl ScheduledTask for Blocking {
    fn name(&self) -> &'static str {
        "blocking.task"
    }

    fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move {
            self.started.notify_one();
            self.release.notified().await;
            Ok(())
        })
    }
}

#[tokio::test]
async fn without_overlapping_skips_a_concurrent_run_and_releases() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let manager = build_manager(vec![
        Schedule::new(Blocking {
            started: started.clone(),
            release: release.clone(),
        })
        .without_overlapping(),
    ]);
    let tick = floor_minute(Utc::now());
    let first_manager = manager.clone();
    let first = tokio::spawn(async move { first_manager.run_tick(tick).await.unwrap() });
    started.notified().await;
    let second = manager.run_tick(tick).await.unwrap();
    assert_eq!(
        second.occurrences[0].outcome,
        OccurrenceOutcome::OverlapSkipped
    );
    release.notify_one();
    assert_eq!(
        first.await.unwrap().occurrences[0].outcome,
        OccurrenceOutcome::Completed
    );
    // Released after completion.
    let third_manager = manager.clone();
    let third = tokio::spawn(async move { third_manager.run_tick(tick).await.unwrap() });
    started.notified().await;
    release.notify_one();
    assert_eq!(
        third.await.unwrap().occurrences[0].outcome,
        OccurrenceOutcome::Completed
    );
}

struct SleepTask {
    name: &'static str,
    duration: Duration,
}

impl ScheduledTask for SleepTask {
    fn name(&self) -> &'static str {
        self.name
    }
    fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move {
            tokio::time::sleep(self.duration).await;
            Ok(())
        })
    }
}

struct PanicTask;
impl ScheduledTask for PanicTask {
    fn name(&self) -> &'static str {
        "panic.task"
    }
    fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move { panic!("task panic") })
    }
}

struct SecretError;
impl ScheduledTask for SecretError {
    fn name(&self) -> &'static str {
        "error.task"
    }
    fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move { anyhow::bail!("password=supersecret") })
    }
}

#[tokio::test]
async fn timeout_panic_and_errors_are_isolated_and_safe() {
    let manager = build_manager(vec![
        Schedule::new(SleepTask {
            name: "timeout.task",
            duration: Duration::from_secs(5),
        })
        .timeout(Duration::from_millis(20)),
        Schedule::new(PanicTask),
        Schedule::new(SecretError),
    ]);
    let report = manager.run_tick(floor_minute(Utc::now())).await.unwrap();
    assert!(report.failed());
    assert_eq!(report.occurrences.len(), 3);
    assert!(
        report
            .occurrences
            .iter()
            .any(|entry| entry.outcome == OccurrenceOutcome::TimedOut)
    );
    assert!(
        report
            .occurrences
            .iter()
            .any(|entry| entry.outcome == OccurrenceOutcome::Panicked)
    );
    let error = report
        .occurrences
        .iter()
        .find(|entry| entry.task == "error.task")
        .unwrap();
    let OccurrenceOutcome::Failed(error) = &error.outcome else {
        panic!("expected failure")
    };
    assert!(!error.contains("supersecret"), "{error}");
    assert!(error.contains(nakara_core::telemetry::REDACTED));
}

struct CountingStore {
    inner: MemoryScheduleStore,
    renewals: AtomicUsize,
}

impl CountingStore {
    fn new() -> Self {
        Self {
            inner: MemoryScheduleStore::new(),
            renewals: AtomicUsize::new(0),
        }
    }
}

impl ScheduleStore for CountingStore {
    fn distributed(&self) -> bool {
        false
    }
    fn claim_occurrence<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> crate::store::StoreFuture<'a, bool> {
        self.inner.claim_occurrence(key, owner, ttl)
    }
    fn acquire_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> crate::store::StoreFuture<'a, bool> {
        self.inner.acquire_lease(key, owner, ttl)
    }
    fn renew_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> crate::store::StoreFuture<'a, bool> {
        self.renewals.fetch_add(1, Ordering::SeqCst);
        self.inner.renew_lease(key, owner, ttl)
    }
    fn release_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
    ) -> crate::store::StoreFuture<'a, bool> {
        self.inner.release_lease(key, owner)
    }
}

#[tokio::test]
async fn long_task_renews_its_overlap_lease() {
    let store = Arc::new(CountingStore::new());
    let config = ScheduleConfig::default().lease_seconds(3);
    let manager = ScheduleManager::from_parts(
        vec![
            Schedule::new(SleepTask {
                name: "renew.task",
                duration: Duration::from_millis(1_100),
            })
            .without_overlapping(),
        ],
        Tz::UTC,
        &config,
        store.clone(),
        Container::new(),
    )
    .unwrap();
    assert_eq!(
        manager
            .run_tick(floor_minute(Utc::now()))
            .await
            .unwrap()
            .occurrences[0]
            .outcome,
        OccurrenceOutcome::Completed
    );
    assert!(store.renewals.load(Ordering::SeqCst) >= 1);
}

#[test]
fn one_server_rejects_a_process_local_store() {
    let error = ScheduleManager::from_parts(
        vec![
            Schedule::new(Count {
                name: "leader.task",
                runs: Arc::new(AtomicUsize::new(0)),
            })
            .on_one_server(),
        ],
        Tz::UTC,
        &ScheduleConfig::default(),
        Arc::new(MemoryScheduleStore::new()),
        Container::new(),
    )
    .err()
    .unwrap();
    assert!(error.contains("not distributed"), "{error}");
}

#[test]
fn catch_up_is_bounded_and_current_tick_always_runs() {
    let manager = build_manager(vec![
        Schedule::new(Count {
            name: "catch.task",
            runs: Arc::new(AtomicUsize::new(0)),
        })
        .catch_up(Duration::from_secs(5 * 60)),
    ]);
    let current = floor_minute(Utc::now());
    let previous = current - ChronoDuration::minutes(20);
    let (ticks, skipped) = manager.catch_up_ticks(previous, current);
    assert_eq!(ticks.len(), 6);
    assert_eq!(ticks[0], current - ChronoDuration::minutes(5));
    assert_eq!(ticks[5], current);
    assert_eq!(skipped, 14);

    let no_catch = build_manager(vec![Schedule::new(Count {
        name: "current.task",
        runs: Arc::new(AtomicUsize::new(0)),
    })]);
    let (ticks, skipped) = no_catch.catch_up_ticks(previous, current);
    assert_eq!(ticks, [current]);
    assert_eq!(skipped, 19);
}

struct ManualClock {
    now: std::sync::Mutex<DateTime<Utc>>,
    changed: tokio::sync::Notify,
}

impl ManualClock {
    fn new(now: DateTime<Utc>) -> Self {
        Self {
            now: std::sync::Mutex::new(now),
            changed: tokio::sync::Notify::new(),
        }
    }

    fn advance(&self, duration: ChronoDuration) {
        *self.now.lock().unwrap() += duration;
        self.changed.notify_waiters();
    }
}

impl ScheduleClock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        *self.now.lock().unwrap()
    }

    fn sleep_until(&self, instant: DateTime<Utc>) -> ClockFuture<'_> {
        Box::pin(async move {
            loop {
                let changed = self.changed.notified();
                if self.now() >= instant {
                    return;
                }
                changed.await;
            }
        })
    }
}

#[tokio::test]
async fn work_loop_uses_injected_clock_and_bounded_catch_up() {
    let start = DateTime::parse_from_rfc3339("2027-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let clock = Arc::new(ManualClock::new(start));
    let runs = Arc::new(AtomicUsize::new(0));
    let manager = ScheduleManager::from_parts_with_clock(
        vec![
            Schedule::new(Count {
                name: "clock.task",
                runs: runs.clone(),
            })
            .catch_up(Duration::from_secs(2 * 60)),
        ],
        Tz::UTC,
        &ScheduleConfig::default(),
        Arc::new(MemoryScheduleStore::new()),
        Container::new(),
        clock.clone(),
    )
    .unwrap();
    let (stop_tx, stop_rx) = oneshot::channel();
    let work = tokio::spawn(async move {
        manager
            .work_until(async {
                let _ = stop_rx.await;
            })
            .await
            .unwrap();
    });
    while runs.load(Ordering::SeqCst) < 1 {
        tokio::task::yield_now().await;
    }
    // Three minutes elapsed, but a two-minute window replays only
    // 00:01, 00:02, and current 00:03 (plus startup = four runs).
    clock.advance(ChronoDuration::minutes(3));
    while runs.load(Ordering::SeqCst) < 4 {
        tokio::task::yield_now().await;
    }
    stop_tx.send(()).unwrap();
    clock.changed.notify_waiters();
    work.await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn shutdown_stops_new_ticks_but_waits_for_current_task() {
    let start = floor_minute(Utc::now());
    let clock = Arc::new(ManualClock::new(start));
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let manager = ScheduleManager::from_parts_with_clock(
        vec![Schedule::new(Blocking {
            started: started.clone(),
            release: release.clone(),
        })],
        Tz::UTC,
        &ScheduleConfig::default(),
        Arc::new(MemoryScheduleStore::new()),
        Container::new(),
        clock,
    )
    .unwrap();
    let (stop_tx, stop_rx) = oneshot::channel();
    let work = tokio::spawn(async move {
        manager
            .work_until(async {
                let _ = stop_rx.await;
            })
            .await
            .unwrap();
    });
    started.notified().await;
    stop_tx.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!work.is_finished(), "shutdown interrupted an active task");
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(1), work)
        .await
        .expect("scheduler stopped after task settled")
        .unwrap();
}

#[test]
fn ticks_between_is_monotonic_and_bounded_by_caller() {
    let current = floor_minute(Utc::now());
    assert_eq!(
        ticks_between(current - ChronoDuration::minutes(2), current),
        [current - ChronoDuration::minutes(1), current]
    );
    assert!(ticks_between(current, current).is_empty());
}

tokio::task_local! {
    static SCOPED: &'static str;
}

struct Scoped;

impl nakara_core::TaskScope for Scoped {
    fn enter<'a>(&'a self, work: nakara_core::ScopedFuture<'a>) -> nakara_core::ScopedFuture<'a> {
        Box::pin(SCOPED.scope("scoped", work))
    }
}

struct ReadsScope(Arc<std::sync::Mutex<Option<&'static str>>>);

impl ScheduledTask for ReadsScope {
    fn name(&self) -> &'static str {
        "reads.scope"
    }

    fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move {
            *self.0.lock().unwrap() = SCOPED.try_with(|value| *value).ok();
            Ok(())
        })
    }
}

#[tokio::test]
async fn tasks_run_inside_the_task_scopes_of_the_managers_container() {
    let seen = Arc::new(std::sync::Mutex::new(None));
    let mut container = Container::new();
    container.bind(nakara_core::TaskScopes::new().with(Scoped));
    let manager = ScheduleManager::from_parts(
        vec![Schedule::new(ReadsScope(seen.clone())).daily_at("07:00")],
        Tz::UTC,
        &ScheduleConfig::default(),
        Arc::new(MemoryScheduleStore::new()),
        container,
    )
    .unwrap();
    let at = DateTime::parse_from_rfc3339("2027-01-02T07:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    manager.run_tick(at).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), Some("scoped"));
}

fn recorded(manager: &ScheduleManager) -> Arc<std::sync::Mutex<Vec<ScheduleEvent>>> {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    manager
        .events()
        .listen(move |event| sink.lock().unwrap().push(event.clone()));
    seen
}

#[tokio::test]
async fn schedule_events_report_start_finish_and_failures_without_secrets() {
    let runs = Arc::new(AtomicUsize::new(0));
    let manager = build_manager(vec![
        Schedule::new(Count {
            name: "count.task",
            runs: runs.clone(),
        }),
        Schedule::new(PanicTask),
        Schedule::new(SecretError),
        Schedule::new(SleepTask {
            name: "timeout.task",
            duration: Duration::from_secs(5),
        })
        .timeout(Duration::from_millis(20)),
    ]);
    manager.events().set_enabled(true);
    let seen = recorded(&manager);
    manager.run_tick(floor_minute(Utc::now())).await.unwrap();

    let seen = seen.lock().unwrap();
    let starting = seen
        .iter()
        .filter(|event| matches!(event, ScheduleEvent::Starting(_)))
        .count();
    assert_eq!(starting, 4);
    let outcome = |task: &str| {
        seen.iter()
            .find(|event| event.run().task == task && !matches!(event, ScheduleEvent::Starting(_)))
            .unwrap_or_else(|| panic!("no result event for {task}"))
    };
    assert!(matches!(
        outcome("count.task"),
        ScheduleEvent::Finished { .. }
    ));
    assert!(matches!(
        outcome("panic.task"),
        ScheduleEvent::Failed {
            kind: FailureKind::Panicked,
            error: None,
            ..
        }
    ));
    assert!(matches!(
        outcome("timeout.task"),
        ScheduleEvent::Failed {
            kind: FailureKind::TimedOut,
            ..
        }
    ));
    match outcome("error.task") {
        ScheduleEvent::Failed {
            kind: FailureKind::Error,
            error: Some(error),
            ..
        } => assert!(!error.contains("supersecret"), "{error}"),
        other => panic!("expected an error failure, got {other:?}"),
    }
}

#[tokio::test]
async fn schedule_events_report_overlap_skips() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let manager = build_manager(vec![
        Schedule::new(Blocking {
            started: started.clone(),
            release: release.clone(),
        })
        .without_overlapping(),
    ]);
    manager.events().set_enabled(true);
    let seen = recorded(&manager);
    let tick = floor_minute(Utc::now());
    let first_manager = manager.clone();
    let first = tokio::spawn(async move { first_manager.run_tick(tick).await.unwrap() });
    started.notified().await;
    manager.run_tick(tick).await.unwrap();
    release.notify_one();
    first.await.unwrap();

    assert!(seen.lock().unwrap().iter().any(|event| matches!(
        event,
        ScheduleEvent::Skipped {
            reason: SkipReason::Overlap,
            ..
        }
    )));
}

#[tokio::test]
async fn schedule_events_are_off_by_default_and_follow_the_config_switch() {
    let build = |config: ScheduleConfig| {
        ScheduleManager::from_parts(
            vec![Schedule::new(Count {
                name: "count.task",
                runs: Arc::new(AtomicUsize::new(0)),
            })],
            Tz::UTC,
            &config,
            Arc::new(MemoryScheduleStore::new()),
            Container::new(),
        )
        .unwrap()
    };
    let manager = build(ScheduleConfig::default());
    assert!(!manager.events().is_enabled());
    let seen = recorded(&manager);
    manager.run_tick(floor_minute(Utc::now())).await.unwrap();
    assert!(seen.lock().unwrap().is_empty());
    assert!(
        build(ScheduleConfig::default().events(true))
            .events()
            .is_enabled()
    );
}
