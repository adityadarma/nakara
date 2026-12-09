use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use crate::{
    Claim, Envelope, FailedJob, Outcome, Queue, QueueFuture, QueueStats, failed_job, unix_millis,
};

#[derive(Default)]
struct State {
    /// Oldest first.
    ready: VecDeque<String>,
    /// `(due_millis, raw)`.
    delayed: Vec<(u64, String)>,
    /// token -> `(lease_until_millis, raw)`.
    leased: HashMap<String, (u64, String)>,
    /// Newest first.
    failed: VecDeque<String>,
}

/// In-process queue (`QueueConnectionConfig::Memory`) with the same
/// semantics as `RedisQueue`: leases, delayed retries, and a failed list.
/// Lost on restart and not shared between processes, so a job dispatched by
/// one command is not seen by `queue:work` in another process. For tests,
/// and for dispatching and working inside one process.
#[derive(Default)]
pub struct MemoryQueue(Mutex<State>);

impl MemoryQueue {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes every delayed job due now, for tests.
    pub fn make_delayed_due(&self) {
        for (due, _) in &mut self.state().delayed {
            *due = 0;
        }
    }
}

impl Queue for MemoryQueue {
    fn push<'a>(&'a self, envelope: &'a Envelope) -> QueueFuture<'a, ()> {
        let raw = serde_json::to_string(envelope);
        Box::pin(async move {
            self.state().ready.push_back(raw?);
            Ok(())
        })
    }

    fn claim<'a>(&'a self, lease: Duration) -> QueueFuture<'a, Option<Claim>> {
        let now = unix_millis();
        let mut state = self.state();
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut state.delayed)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        state.delayed = waiting;
        state.ready.extend(due.into_iter().map(|(_, raw)| raw));
        let expired: Vec<String> = state
            .leased
            .iter()
            .filter(|(_, (until, _))| *until <= now)
            .map(|(token, _)| token.clone())
            .collect();
        for token in expired {
            if let Some((_, raw)) = state.leased.remove(&token) {
                state.ready.push_back(raw);
            }
        }
        let claim = state.ready.pop_front().map(|raw| {
            let token = uuid::Uuid::new_v4().to_string();
            let until = now + lease.as_millis() as u64;
            state.leased.insert(token.clone(), (until, raw.clone()));
            Claim { token, raw }
        });
        Box::pin(async move { Ok(claim) })
    }

    fn finish<'a>(&'a self, claim: &'a Claim, outcome: Outcome) -> QueueFuture<'a, bool> {
        let mut state = self.state();
        let released = state.leased.remove(&claim.token).is_some();
        if released {
            match outcome {
                Outcome::Ack => {}
                Outcome::Retry { raw, due_millis } => state.delayed.push((due_millis, raw)),
                Outcome::Fail(raw) => state.failed.push_front(raw),
            }
        }
        Box::pin(async move { Ok(released) })
    }

    fn failed<'a>(&'a self) -> QueueFuture<'a, Vec<FailedJob>> {
        let failed = self
            .state()
            .failed
            .iter()
            .map(|raw| failed_job(raw))
            .collect();
        Box::pin(async move { Ok(failed) })
    }

    /// Counts this process's jobs under one lock.
    fn stats(&self) -> QueueFuture<'_, QueueStats> {
        let now = unix_millis();
        let state = self.state();
        let due = state.delayed.iter().filter(|(at, _)| *at <= now).count();
        let expired = state
            .leased
            .values()
            .filter(|(until, _)| *until <= now)
            .count();
        let stats = QueueStats {
            ready: (state.ready.len() + due + expired) as u64,
            delayed: (state.delayed.len() - due) as u64,
            leased: (state.leased.len() - expired) as u64,
            failed: state.failed.len() as u64,
        };
        Box::pin(async move { Ok(stats) })
    }

    fn retry<'a>(&'a self, id: Option<&'a str>) -> QueueFuture<'a, usize> {
        let mut state = self.state();
        let mut kept = VecDeque::new();
        let mut retried = 0;
        for raw in std::mem::take(&mut state.failed) {
            match serde_json::from_str::<Envelope>(&raw) {
                Ok(mut job) if id.is_none_or(|id| id == job.id) => {
                    job.attempts = 0;
                    job.last_error = None;
                    match serde_json::to_string(&job) {
                        Ok(fresh) => {
                            state.ready.push_back(fresh);
                            retried += 1;
                        }
                        Err(_) => kept.push_back(raw),
                    }
                }
                _ => kept.push_back(raw),
            }
        }
        state.failed = kept;
        Box::pin(async move { Ok(retried) })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/memory.rs"]
mod tests;
