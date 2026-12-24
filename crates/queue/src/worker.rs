use std::{
    collections::HashSet,
    future::Future,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use nakara_core::{Container, CorrelationId, EventBus, telemetry::redact_text};
use serde_json::Value;
use tracing::Instrument;

use crate::{
    Claim, Envelope, JobAttempt, JobError, JobEvent, JobHandler, Outcome, Queue, unix_millis,
};

/// Time a claimed job stays leased beyond its timeout, so a slow
/// acknowledgement does not hand the job to another worker.
pub(crate) const LEASE_GRACE: Duration = Duration::from_secs(30);

/// `tracing` target of the per-attempt job events, for example
/// `LOG_LEVEL=info,nakara_queue::job=info`.
pub const JOB_EVENTS: &str = "nakara_queue::job";

/// Runs jobs from one `Queue`: each attempt in its own task with a timeout,
/// failures retried with exponential backoff (2, 4, 8 ... 256 s) until
/// `max_attempts`, then moved to the failed list. Delivery is
/// at-least-once. Several workers may share a queue.
///
/// Every attempt logs one event with target `JOB_EVENTS` and the fields
/// `connection`, `job` (handler name), `id`, `attempt`, `max_attempts`,
/// `duration_ms`, and `outcome`:
///
/// - `completed` (info);
/// - `retrying` (warn), with `retry_in_ms`, `error_code`, `error_message`;
/// - `failed` (error), moved to the failed list, with `error_code` and
///   `error_message`. A timeout has `error_code = "job_timed_out"`.
///
/// `lease_lost` (warn) follows when the lease expired before the outcome
/// was stored, so the job may run again; `unreadable` (warn) when a stored
/// entry is not a job. Events never contain payloads or error sources;
/// `error_message` is the operator-safe `JobError::message`.
pub struct Worker {
    queue: Arc<dyn Queue>,
    job_timeout: Duration,
    lease: Duration,
    poll_interval: Duration,
    container: Container,
    connection: String,
    events: EventBus<JobEvent>,
}

impl Worker {
    pub fn new(queue: Arc<dyn Queue>, job_timeout: Duration, poll_interval: Duration) -> Self {
        Self {
            queue,
            job_timeout,
            lease: job_timeout + LEASE_GRACE,
            poll_interval,
            container: Container::new(),
            connection: String::new(),
            events: EventBus::new(),
        }
    }

    /// Listeners of this worker's `JobEvent`s. `QueueManager::worker` hands
    /// out workers that share the manager's bus.
    pub fn events(&self) -> &EventBus<JobEvent> {
        &self.events
    }

    /// Replaces the event bus, to share one between workers.
    pub fn with_events(mut self, events: EventBus<JobEvent>) -> Self {
        self.events = events;
        self
    }

    /// Connection name recorded in job events. `QueueManager::worker` sets
    /// it to the connection the worker uses.
    pub fn with_connection_name(mut self, connection: impl Into<String>) -> Self {
        self.connection = connection.into();
        self
    }

    /// Container passed to every `JobHandler::handle`. Empty by default.
    pub fn with_container(mut self, container: Container) -> Self {
        self.container = container;
        self
    }

    /// How long a claimed job stays reserved. Defaults to the job timeout
    /// plus 30 seconds.
    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease;
        self
    }

    pub fn queue(&self) -> &Arc<dyn Queue> {
        &self.queue
    }

    /// Claim and process one job. Returns `false` when the queue is empty.
    pub async fn work_once(&self, handlers: &[Arc<dyn JobHandler>]) -> Result<bool> {
        let Some(claim) = self.queue.claim(self.lease).await? else {
            return Ok(false);
        };
        self.process(&claim, handlers).await?;
        Ok(true)
    }

    /// Work until SIGINT or SIGTERM. A running job is finished before stopping.
    pub async fn run(&self, handlers: &[Arc<dyn JobHandler>]) -> Result<()> {
        self.run_until(handlers, shutdown_signal()).await
    }

    /// Work until `shutdown` completes. Shutdown is checked between jobs, so a
    /// running job is never interrupted by it.
    pub async fn run_until(
        &self,
        handlers: &[Arc<dyn JobHandler>],
        shutdown: impl Future<Output = ()>,
    ) -> Result<()> {
        let mut names = HashSet::new();
        if let Some(handler) = handlers
            .iter()
            .find(|handler| !names.insert(handler.name()))
        {
            bail!("job handler `{}` registered twice", handler.name());
        }
        self.queue.prepare().await.context("prepare the queue")?;

        tokio::pin!(shutdown);
        loop {
            let stop = tokio::select! {
                biased;
                _ = shutdown.as_mut() => true,
                _ = std::future::ready(()) => false,
            };
            if stop {
                break;
            }
            let idle = match self.queue.claim(self.lease).await {
                Ok(Some(claim)) => {
                    if let Err(error) = self.process(&claim, handlers).await {
                        // The lease expires and the job runs again; keep the worker alive.
                        let safe_error = redact_text(&error.to_string());
                        tracing::error!(%safe_error, "could not record job result");
                    }
                    false
                }
                Ok(None) => true,
                Err(error) => {
                    let safe_error = redact_text(&error.to_string());
                    tracing::error!(%safe_error, "could not claim a job");
                    true
                }
            };
            if idle {
                tokio::select! {
                    biased;
                    _ = shutdown.as_mut() => break,
                    _ = tokio::time::sleep(self.poll_interval) => {}
                }
            }
        }
        tracing::info!("queue worker stopped");
        Ok(())
    }

    async fn process(&self, claim: &Claim, handlers: &[Arc<dyn JobHandler>]) -> Result<()> {
        let connection = self.connection.as_str();
        let job: Envelope = match serde_json::from_str(&claim.raw) {
            Ok(job) => job,
            Err(_) => {
                // The entry is not shown: it may hold application data.
                let correlation = CorrelationId::new();
                tracing::warn!(
                    target: JOB_EVENTS,
                    correlation_id = %correlation,
                    connection,
                    outcome = "unreadable",
                    bytes = claim.raw.len(),
                    "unreadable job moved to the failed list"
                );
                self.events.emit_with(|| JobEvent::Unreadable {
                    connection: connection.to_owned(),
                    bytes: claim.raw.len(),
                    correlation_id: correlation.clone(),
                });
                self.queue
                    .finish(claim, Outcome::Fail(claim.raw.clone()))
                    .await?;
                return Ok(());
            }
        };
        let correlation = job.correlation_id.clone();
        let safe_job = redact_text(&job.name);
        let safe_id = redact_text(&job.id);
        let span = tracing::info_span!(
            target: JOB_EVENTS,
            "queue.job",
            correlation_id = %correlation,
            connection,
            job = %safe_job,
            id = %safe_id,
        );
        correlation
            .clone()
            .scope(
                self.process_job(claim, handlers, job, correlation, safe_job, safe_id)
                    .instrument(span),
            )
            .await
    }

    async fn process_job(
        &self,
        claim: &Claim,
        handlers: &[Arc<dyn JobHandler>],
        mut job: Envelope,
        correlation: CorrelationId,
        safe_job: String,
        safe_id: String,
    ) -> Result<()> {
        let connection = self.connection.as_str();
        let attempt = job.attempts + 1;
        let max_attempts = job.max_attempts;
        let info = || JobAttempt {
            connection: connection.to_owned(),
            job: safe_job.clone(),
            id: safe_id.clone(),
            attempt,
            max_attempts,
            correlation_id: correlation.clone(),
        };
        self.events.emit_with(|| JobEvent::Processing(info()));
        let started = Instant::now();
        let result = match handlers.iter().find(|handler| handler.name() == job.name) {
            Some(handler) => self.execute(handler.clone(), job.payload.clone()).await,
            None => Err(JobError::new(
                "handler_not_found",
                format!("no handler registered for job `{}`", job.name),
            )),
        };
        let elapsed = started.elapsed();
        let duration_ms = elapsed.as_millis() as u64;
        let outcome = match result {
            Ok(()) => {
                tracing::info!(
                    target: JOB_EVENTS,
                    correlation_id = %correlation,
                    connection,
                    job = %safe_job,
                    id = %safe_id,
                    attempt,
                    max_attempts = job.max_attempts,
                    duration_ms,
                    outcome = "completed",
                    "job completed"
                );
                self.events.emit_with(|| JobEvent::Processed {
                    job: info(),
                    duration: elapsed,
                });
                Outcome::Ack
            }
            Err(error) => {
                job.attempts = attempt;
                // Never persist the internal source; it may contain credentials,
                // URLs, SQL, or payload data. JobError's safe surface also
                // uses the centralized redaction policy.
                job.last_error = Some(error.persisted());
                let raw = serde_json::to_string(&job)?;
                if job.attempts >= job.max_attempts {
                    tracing::error!(
                        target: JOB_EVENTS,
                        correlation_id = %correlation,
                        connection,
                        job = %safe_job,
                        id = %safe_id,
                        attempt,
                        max_attempts = job.max_attempts,
                        duration_ms,
                        outcome = "failed",
                        error_code = error.code(),
                        error_message = error.message(),
                        "job failed"
                    );
                    self.events.emit_with(|| JobEvent::Failed {
                        job: info(),
                        duration: elapsed,
                        error_code: error.code().to_owned(),
                        error_message: error.message().to_owned(),
                    });
                    Outcome::Fail(raw)
                } else {
                    let delay_ms = 2_u64.saturating_pow(job.attempts.min(8)) * 1000;
                    tracing::warn!(
                        target: JOB_EVENTS,
                        correlation_id = %correlation,
                        connection,
                        job = %safe_job,
                        id = %safe_id,
                        attempt,
                        max_attempts = job.max_attempts,
                        duration_ms,
                        outcome = "retrying",
                        retry_in_ms = delay_ms,
                        error_code = error.code(),
                        error_message = error.message(),
                        "job will be retried"
                    );
                    self.events.emit_with(|| JobEvent::Retrying {
                        job: info(),
                        duration: elapsed,
                        retry_in: Duration::from_millis(delay_ms),
                        error_code: error.code().to_owned(),
                        error_message: error.message().to_owned(),
                    });
                    Outcome::Retry {
                        raw,
                        due_millis: unix_millis() + delay_ms,
                    }
                }
            }
        };
        if !self.queue.finish(claim, outcome).await? {
            tracing::warn!(
                target: JOB_EVENTS,
                correlation_id = %correlation,
                connection,
                job = %safe_job,
                id = %safe_id,
                attempt,
                outcome = "lease_lost",
                "lease expired before the job finished; it may run again"
            );
            self.events.emit_with(|| JobEvent::LeaseLost(info()));
        }
        Ok(())
    }

    /// Runs the handler in its own task so a panic or timeout fails only this job.
    async fn execute(
        &self,
        handler: Arc<dyn JobHandler>,
        payload: Value,
    ) -> std::result::Result<(), JobError> {
        let container = self.container.clone();
        let correlation = CorrelationId::current_or_new();
        let span = tracing::Span::current();
        let mut task = tokio::spawn(
            correlation.scope(
                async move { container.scoped(handler.handle(payload, &container)).await }
                    .instrument(span),
            ),
        );
        match tokio::time::timeout(self.job_timeout, &mut task).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(error))) => Err(error),
            Ok(Err(error)) if error.is_panic() => {
                Err(JobError::new("job_panicked", "job handler panicked"))
            }
            Ok(Err(error)) => Err(
                JobError::new("job_task_failed", "job task could not complete")
                    .with_source(anyhow::anyhow!(error)),
            ),
            Err(_) => {
                task.abort();
                Err(JobError::new(
                    "job_timed_out",
                    format!("job timed out after {} ms", self.job_timeout.as_millis()),
                ))
            }
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received; finishing the current job");
}

/// Shared tests run against every driver.
#[cfg(test)]
#[path = "../tests/unit/worker_support.rs"]
pub(crate) mod test_support;
