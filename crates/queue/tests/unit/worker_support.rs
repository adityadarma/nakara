// Compiled as a child module to retain access to crate-private details.
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{FailedJob, JobError, JobFuture, dispatch};

pub(crate) enum Behavior {
    Succeed,
    Fail,
    Sleep(Duration),
    Panic,
    Unsafe,
}

struct Probe {
    behavior: Behavior,
    runs: Arc<AtomicUsize>,
}

impl JobHandler for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn handle<'a>(&'a self, _payload: Value, _container: &'a Container) -> JobFuture<'a> {
        Box::pin(async move {
            match self.behavior {
                Behavior::Succeed => {}
                Behavior::Fail => return Err(JobError::new("probe_failed", "probe failed")),
                Behavior::Sleep(duration) => tokio::time::sleep(duration).await,
                Behavior::Panic => panic!("probe panicked"),
                Behavior::Unsafe => {
                    return Err(JobError::new(
                        "UPSTREAM ERROR!",
                        format!("Could not connect\n{}", "x".repeat(1000)),
                    )
                    .with_source(anyhow::anyhow!("postgres://admin:supersecret@db/app")));
                }
            }
            self.runs.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

pub(crate) fn probe(behavior: Behavior) -> (Vec<Arc<dyn JobHandler>>, Arc<AtomicUsize>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let handler: Arc<dyn JobHandler> = Arc::new(Probe {
        behavior,
        runs: runs.clone(),
    });
    (vec![handler], runs)
}

pub(crate) fn only_job(failed: Vec<FailedJob>) -> Envelope {
    match failed.as_slice() {
        [FailedJob::Job(job)] => job.clone(),
        other => panic!("expected one failed job, got {other:?}"),
    }
}

fn worker(queue: Arc<dyn Queue>) -> Worker {
    Worker::new(queue, Duration::from_millis(300), Duration::from_millis(20))
}

/// Success, failure with backoff, retry, timeout, panic, expired
/// leases, unreadable entries, and graceful shutdown on `queue`.
/// `make_due` makes every delayed job due now.
pub(crate) async fn exercise<F, Fut>(queue: Arc<dyn Queue>, make_due: F)
where
    F: Fn() -> Fut,
    Fut: Future<Output = ()>,
{
    let worker = worker(queue.clone());
    let (handlers, runs) = probe(Behavior::Succeed);
    dispatch(queue.as_ref(), "probe", &(), 3).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());
    assert!(!worker.work_once(&handlers).await.unwrap());
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // Failure: backoff keeps the job out until due, then it fails.
    let (handlers, _) = probe(Behavior::Fail);
    let id = dispatch(queue.as_ref(), "probe", &(), 2).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());
    assert!(!worker.work_once(&handlers).await.unwrap());
    make_due().await;
    assert!(worker.work_once(&handlers).await.unwrap());
    let job = only_job(queue.failed().await.unwrap());
    assert_eq!((job.id.as_str(), job.attempts), (id.as_str(), 2));
    assert_eq!(
        job.last_error.as_deref(),
        Some("probe_failed: probe failed")
    );
    assert_eq!(queue.retry(Some("unknown")).await.unwrap(), 0);
    assert_eq!(queue.retry(Some(&id)).await.unwrap(), 1);
    assert!(queue.failed().await.unwrap().is_empty());
    let (handlers, runs) = probe(Behavior::Succeed);
    assert!(worker.work_once(&handlers).await.unwrap());
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // Timeout and panic fail only the job.
    for (behavior, error) in [
        (Behavior::Sleep(Duration::from_secs(5)), "job_timed_out:"),
        (Behavior::Panic, "job_panicked:"),
    ] {
        let (handlers, runs) = probe(behavior);
        dispatch(queue.as_ref(), "probe", &(), 1).await.unwrap();
        let started = std::time::Instant::now();
        assert!(worker.work_once(&handlers).await.unwrap());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        let job = only_job(queue.failed().await.unwrap());
        assert!(job.last_error.unwrap().starts_with(error));
        queue.retry(None).await.unwrap();
        let (drain, _) = probe(Behavior::Succeed);
        assert!(worker.work_once(&drain).await.unwrap());
    }

    // An expired lease returns the job and rejects the stale worker.
    dispatch(queue.as_ref(), "probe", &(), 3).await.unwrap();
    let stale = queue
        .claim(Duration::from_millis(50))
        .await
        .unwrap()
        .unwrap();
    assert!(
        queue
            .claim(Duration::from_millis(50))
            .await
            .unwrap()
            .is_none()
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let fresh = queue.claim(Duration::from_secs(5)).await.unwrap().unwrap();
    assert_eq!(fresh.raw, stale.raw);
    assert!(!queue.finish(&stale, Outcome::Ack).await.unwrap());
    assert!(queue.finish(&fresh, Outcome::Ack).await.unwrap());

    // Graceful shutdown waits for the running job.
    let (handlers, runs) = probe(Behavior::Sleep(Duration::from_millis(150)));
    dispatch(queue.as_ref(), "probe", &(), 1).await.unwrap();
    dispatch(queue.as_ref(), "probe", &(), 1).await.unwrap();
    worker
        .run_until(&handlers, tokio::time::sleep(Duration::from_millis(30)))
        .await
        .unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    let (drain, _) = probe(Behavior::Succeed);
    assert!(worker.work_once(&drain).await.unwrap());
    assert!(!worker.work_once(&drain).await.unwrap());

    let (twice, _) = probe(Behavior::Succeed);
    let twice = [twice[0].clone(), twice[0].clone()];
    assert!(
        worker
            .run_until(&twice, std::future::ready(()))
            .await
            .unwrap_err()
            .to_string()
            .contains("registered twice")
    );
}

/// The `QueueStats` meaning every driver must report: one job in each
/// state, plus a due retry and an expired lease counted as ready.
/// `make_due` makes every delayed job due now.
pub(crate) async fn exercise_stats<F, Fut>(queue: Arc<dyn Queue>, make_due: F)
where
    F: Fn() -> Fut,
    Fut: Future<Output = ()>,
{
    let stats = |ready, delayed, leased, failed| crate::QueueStats {
        ready,
        delayed,
        leased,
        failed,
    };
    assert_eq!(queue.stats().await.unwrap(), stats(0, 0, 0, 0));
    for _ in 0..4 {
        dispatch(queue.as_ref(), "probe", &(), 3).await.unwrap();
    }
    assert_eq!(queue.stats().await.unwrap(), stats(4, 0, 0, 0));
    // One leased, one retried later, one failed, one left ready.
    let leased = queue.claim(Duration::from_secs(60)).await.unwrap().unwrap();
    let retried = queue.claim(Duration::from_secs(60)).await.unwrap().unwrap();
    let due_millis = crate::unix_millis() + 60_000;
    queue
        .finish(
            &retried,
            Outcome::Retry {
                raw: retried.raw.clone(),
                due_millis,
            },
        )
        .await
        .unwrap();
    let failed = queue.claim(Duration::from_secs(60)).await.unwrap().unwrap();
    queue
        .finish(&failed, Outcome::Fail(failed.raw.clone()))
        .await
        .unwrap();
    assert_eq!(queue.stats().await.unwrap(), stats(1, 1, 1, 1));
    // A due retry is ready before any claim moves it.
    make_due().await;
    assert_eq!(queue.stats().await.unwrap(), stats(2, 0, 1, 1));
    // So is a job whose lease expired.
    let short = queue
        .claim(Duration::from_millis(50))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(queue.stats().await.unwrap(), stats(1, 0, 2, 1));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(queue.stats().await.unwrap(), stats(2, 0, 1, 1));
    assert!(queue.finish(&leased, Outcome::Ack).await.unwrap());
    assert_eq!(queue.stats().await.unwrap(), stats(2, 0, 0, 1));
    // Until another claim hands it out, the late worker can still
    // finish an expired lease.
    assert!(queue.finish(&short, Outcome::Ack).await.unwrap());
    assert_eq!(queue.stats().await.unwrap(), stats(1, 0, 0, 1));
}

/// Fields of every event with target `JOB_EVENTS`.
#[derive(Clone, Default)]
struct Events(Arc<std::sync::Mutex<Vec<std::collections::BTreeMap<String, String>>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Events {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != JOB_EVENTS {
            return;
        }
        struct Fields<'a>(&'a mut std::collections::BTreeMap<String, String>);
        impl tracing::field::Visit for Fields<'_> {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.insert(
                    field.name().to_owned(),
                    format!("{value:?}").trim_matches('"').to_owned(),
                );
            }
        }
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("level".into(), event.metadata().level().to_string());
        event.record(&mut Fields(&mut fields));
        self.0.lock().unwrap().push(fields);
    }
}

fn event_store() -> &'static Events {
    use std::sync::OnceLock;
    use tracing_subscriber::layer::SubscriberExt;

    static EVENTS: OnceLock<Events> = OnceLock::new();
    EVENTS.get_or_init(|| {
        let events = Events::default();
        tracing::subscriber::set_global_default(
            tracing_subscriber::registry().with(events.clone()),
        )
        .expect("queue tests install one tracing subscriber");
        events
    })
}

#[tokio::test]
async fn every_attempt_logs_one_safe_structured_event() {
    let events = event_store();
    events.0.lock().unwrap().clear();
    let queue = Arc::new(crate::MemoryQueue::new());
    let worker = worker(queue.clone()).with_connection_name("jobs");
    let secret = serde_json::json!({"password": "payload-secret"});

    let (handlers, _) = probe(Behavior::Succeed);
    dispatch(queue.as_ref(), "probe", &secret, 3).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());

    let (handlers, _) = probe(Behavior::Unsafe);
    dispatch(queue.as_ref(), "probe", &secret, 2).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());
    queue.make_delayed_due();
    assert!(worker.work_once(&handlers).await.unwrap());

    let (handlers, _) = probe(Behavior::Sleep(Duration::from_secs(5)));
    dispatch(queue.as_ref(), "probe", &secret, 1).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());

    let events: Vec<_> = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.get("connection").is_some_and(|value| value == "jobs"))
        .cloned()
        .collect();
    let field = |index: usize, name: &str| events[index].get(name).cloned().unwrap_or_default();
    let summary: Vec<(String, String, String, String)> = (0..events.len())
        .map(|index| {
            (
                field(index, "outcome"),
                field(index, "level"),
                field(index, "attempt"),
                field(index, "error_code"),
            )
        })
        .collect();
    let row = |outcome: &str, level: &str, attempt: &str, code: &str| {
        (
            outcome.to_owned(),
            level.to_owned(),
            attempt.to_owned(),
            code.to_owned(),
        )
    };
    assert_eq!(
        summary,
        [
            row("completed", "INFO", "1", ""),
            row("retrying", "WARN", "1", "upstream_error"),
            row("failed", "ERROR", "2", "upstream_error"),
            row("failed", "ERROR", "1", "job_timed_out"),
        ]
    );
    for event in &events {
        assert_eq!(event["connection"], "jobs");
        assert_eq!(event["job"], "probe");
        assert!(event["correlation_id"].parse::<CorrelationId>().is_ok());
        assert!(event["duration_ms"].parse::<u64>().is_ok());
        assert!(event.contains_key("id") && event.contains_key("max_attempts"));
        let visible = format!("{event:?}");
        assert!(!visible.contains("payload-secret"), "{visible}");
        assert!(!visible.contains("supersecret"), "{visible}");
    }
    assert_eq!(events[1]["retry_in_ms"], "2000");
    assert_eq!(
        events[1]["correlation_id"], events[2]["correlation_id"],
        "a retry keeps its correlation ID"
    );
    assert_ne!(events[0]["correlation_id"], events[1]["correlation_id"]);
    assert!(events[3]["duration_ms"].parse::<u64>().unwrap() >= 300);
}

pub(crate) async fn assert_unsafe_error_is_redacted(queue: Arc<dyn Queue>) {
    let worker = worker(queue.clone());
    let (handlers, _) = probe(Behavior::Unsafe);
    dispatch(
        queue.as_ref(),
        "probe",
        &serde_json::json!({
            "password": "payload-secret",
            "nested": {"access_token": "token-secret"},
            "safe": "visible",
        }),
        1,
    )
    .await
    .unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());
    let job = only_job(queue.failed().await.unwrap());
    let payload = serde_json::to_string(&job.payload).unwrap();
    assert!(!payload.contains("payload-secret"), "{payload}");
    assert!(!payload.contains("token-secret"), "{payload}");
    assert!(payload.contains("visible"));
    let visible = job.last_error.expect("safe error persisted");
    assert!(visible.starts_with("upstream_error: Could not connect "));
    assert!(!visible.contains("supersecret"));
    assert!(!visible.chars().any(char::is_control));
    assert!(
        visible.chars().count() <= crate::MAX_JOB_ERROR_CODE + 2 + crate::MAX_JOB_ERROR_MESSAGE
    );

    // `failed()` is an operator-safe projection. The backend keeps the
    // original raw payload privately so retry still runs the same job.
    assert_eq!(queue.retry(Some(&job.id)).await.unwrap(), 1);
    let retried = queue.claim(Duration::from_secs(60)).await.unwrap().unwrap();
    let raw: Envelope = serde_json::from_str(&retried.raw).unwrap();
    assert_eq!(raw.payload["password"], "payload-secret");
    assert_eq!(raw.payload["nested"]["access_token"], "token-secret");
    assert!(queue.finish(&retried, Outcome::Ack).await.unwrap());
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

impl JobHandler for ReadsScope {
    fn name(&self) -> &'static str {
        "reads_scope"
    }
    fn handle<'a>(&'a self, _payload: Value, _container: &'a Container) -> JobFuture<'a> {
        Box::pin(async move {
            *self.0.lock().unwrap() = SCOPED.try_with(|value| *value).ok();
            Ok(())
        })
    }
}

#[tokio::test]
async fn jobs_run_inside_the_task_scopes_of_the_workers_container() {
    let queue = Arc::new(crate::MemoryQueue::new());
    let mut container = Container::new();
    container.bind(nakara_core::TaskScopes::new().with(Scoped));
    let seen = Arc::new(std::sync::Mutex::new(None));
    let handlers: Vec<Arc<dyn JobHandler>> = vec![Arc::new(ReadsScope(seen.clone()))];
    dispatch(queue.as_ref(), "reads_scope", &(), 1)
        .await
        .unwrap();
    let worker = worker(queue).with_container(container);
    assert!(worker.work_once(&handlers).await.unwrap());
    assert_eq!(*seen.lock().unwrap(), Some("scoped"));
}

fn recorded(worker: &Worker) -> Arc<std::sync::Mutex<Vec<JobEvent>>> {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    worker
        .events()
        .listen(move |event| sink.lock().unwrap().push(event.clone()));
    seen
}

#[tokio::test]
async fn job_events_follow_each_attempt_through_retry_and_failure() {
    let queue = Arc::new(crate::MemoryQueue::new());
    let worker = worker(queue.clone()).with_connection_name("sync");
    let seen = recorded(&worker);
    let (handlers, _) = probe(Behavior::Fail);
    let id = dispatch(queue.as_ref(), "probe", &(), 2).await.unwrap();

    assert!(worker.work_once(&handlers).await.unwrap());
    queue.make_delayed_due();
    assert!(worker.work_once(&handlers).await.unwrap());

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    let JobEvent::Processing(first) = &seen[0] else {
        panic!("expected Processing, got {:?}", seen[0]);
    };
    assert_eq!(
        (first.job.as_str(), first.id.as_str(), first.attempt),
        ("probe", id.as_str(), 1)
    );
    assert_eq!((first.connection.as_str(), first.max_attempts), ("sync", 2));
    match &seen[1] {
        JobEvent::Retrying {
            job,
            retry_in,
            error_code,
            error_message,
            ..
        } => {
            assert_eq!(job.attempt, 1);
            assert_eq!(*retry_in, Duration::from_secs(2));
            assert_eq!(error_code, "probe_failed");
            assert_eq!(error_message, "probe failed");
        }
        other => panic!("expected Retrying, got {other:?}"),
    }
    assert!(matches!(&seen[2], JobEvent::Processing(job) if job.attempt == 2));
    assert!(matches!(&seen[3], JobEvent::Failed { job, .. } if job.attempt == 2));
}

#[tokio::test]
async fn job_events_report_success_and_duration() {
    let queue = Arc::new(crate::MemoryQueue::new());
    let worker = worker(queue.clone());
    let seen = recorded(&worker);
    let (handlers, _) = probe(Behavior::Sleep(Duration::from_millis(30)));
    dispatch(queue.as_ref(), "probe", &(), 1).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());

    let seen = seen.lock().unwrap();
    assert!(matches!(&seen[0], JobEvent::Processing(_)));
    match &seen[1] {
        JobEvent::Processed { duration, .. } => assert!(*duration >= Duration::from_millis(30)),
        other => panic!("expected Processed, got {other:?}"),
    }
}

#[tokio::test]
async fn job_events_never_carry_the_error_source() {
    let queue = Arc::new(crate::MemoryQueue::new());
    let worker = worker(queue.clone());
    let seen = recorded(&worker);
    let (handlers, _) = probe(Behavior::Unsafe);
    dispatch(queue.as_ref(), "probe", &(), 1).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());
    let text = format!("{:?}", seen.lock().unwrap());
    assert!(!text.contains("supersecret"), "{text}");
}

#[tokio::test]
async fn a_disabled_event_bus_delivers_nothing() {
    let queue = Arc::new(crate::MemoryQueue::new());
    let worker = worker(queue.clone());
    let seen = recorded(&worker);
    worker.events().set_enabled(false);
    let (handlers, _) = probe(Behavior::Succeed);
    dispatch(queue.as_ref(), "probe", &(), 1).await.unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());
    assert!(seen.lock().unwrap().is_empty());
}
