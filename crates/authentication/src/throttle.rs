use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use crate::{
    AuthError, StoreFuture,
    config::Throttling,
    driver::{digest, now},
};

/// The request's client address, for throttling. The framework does not know
/// whether a proxy sits in front of the server, so it never reads
/// `X-Forwarded-For` itself: a middleware that trusts its own proxy inserts
/// this into the request extensions. Without it only the per-account limit
/// applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientAddress(pub String);

/// Counters behind login throttling. `MemoryThrottleStore` serves one
/// process; with several servers, implement this over a shared store.
pub trait ThrottleStore: Send + Sync + 'static {
    /// Counts one failure under `key`. The first failure opens a window of
    /// `decay_seconds`; the count restarts when the window ends. Returns the
    /// count in the current window.
    fn hit<'a>(&'a self, key: &'a str, decay_seconds: u64) -> StoreFuture<'a, u64>;

    /// Failures counted in the live window of `key` and the seconds until it
    /// ends; `None` without a live window.
    fn attempts<'a>(&'a self, key: &'a str) -> StoreFuture<'a, Option<(u64, u64)>>;

    fn clear<'a>(&'a self, key: &'a str) -> StoreFuture<'a, ()>;
}

/// Keeps counters in this process's memory.
#[derive(Default)]
pub struct MemoryThrottleStore {
    entries: Mutex<HashMap<String, (u64, i64)>>,
}

/// Expired counters are swept when the map grows past this size.
const SWEEP_AT: usize = 10_000;

impl MemoryThrottleStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, (u64, i64)>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ThrottleStore for MemoryThrottleStore {
    fn hit<'a>(&'a self, key: &'a str, decay_seconds: u64) -> StoreFuture<'a, u64> {
        Box::pin(async move {
            let at = now();
            let mut entries = self.entries();
            if entries.len() >= SWEEP_AT {
                entries.retain(|_, (_, until)| *until > at);
            }
            let entry = entries.entry(key.to_owned()).or_insert((0, 0));
            if entry.1 <= at {
                *entry = (
                    0,
                    at.saturating_add(i64::try_from(decay_seconds).unwrap_or(i64::MAX)),
                );
            }
            entry.0 += 1;
            Ok(entry.0)
        })
    }

    fn attempts<'a>(&'a self, key: &'a str) -> StoreFuture<'a, Option<(u64, u64)>> {
        Box::pin(async move {
            let at = now();
            Ok(self
                .entries()
                .get(key)
                .filter(|(_, until)| *until > at)
                .map(|(count, until)| (*count, (*until - at) as u64)))
        })
    }

    fn clear<'a>(&'a self, key: &'a str) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            self.entries().remove(key);
            Ok(())
        })
    }
}

/// Applies `ThrottleConfig` to a `ThrottleStore`. Custom guards can use it
/// through `GuardContext::throttler`.
pub struct Throttler {
    limits: Throttling,
    store: Arc<dyn ThrottleStore>,
}

fn fail(error: String) -> AuthError {
    AuthError::Internal(error)
}

impl Throttler {
    pub(crate) fn new(limits: Throttling, store: Arc<dyn ThrottleStore>) -> Self {
        Self { limits, store }
    }

    /// Keys are hashed, so user-supplied uids of any length cost a fixed key
    /// size. `client` is `None` without a `ClientAddress`.
    fn keys(guard: &str, uid: &str, client: Option<&ClientAddress>) -> (Option<String>, String) {
        let uid = uid.to_lowercase();
        let account = digest(&format!("account|{guard}|{uid}"));
        let client = client.map(|client| digest(&format!("client|{guard}|{uid}|{}", client.0)));
        (client, account)
    }

    /// `TooManyAttempts` while either counter is at its limit.
    pub async fn ensure(
        &self,
        guard: &str,
        uid: &str,
        client: Option<&ClientAddress>,
    ) -> Result<(), AuthError> {
        let (client_key, account_key) = Self::keys(guard, uid, client);
        let mut retry_after = 0;
        if let Some(key) = &client_key
            && let Some((count, wait)) = self.store.attempts(key).await.map_err(fail)?
            && count >= u64::from(self.limits.max_attempts)
        {
            retry_after = retry_after.max(wait);
        }
        if let Some((count, wait)) = self.store.attempts(&account_key).await.map_err(fail)?
            && count >= u64::from(self.limits.account_max_attempts)
        {
            retry_after = retry_after.max(wait);
        }
        if retry_after > 0 {
            return Err(AuthError::TooManyAttempts { retry_after });
        }
        Ok(())
    }

    /// Records a failed login.
    pub async fn failed(
        &self,
        guard: &str,
        uid: &str,
        client: Option<&ClientAddress>,
    ) -> Result<(), AuthError> {
        let (client_key, account_key) = Self::keys(guard, uid, client);
        if let Some(key) = &client_key {
            self.store
                .hit(key, self.limits.decay_seconds)
                .await
                .map_err(fail)?;
        }
        self.store
            .hit(&account_key, self.limits.account_decay_seconds)
            .await
            .map_err(fail)?;
        Ok(())
    }

    /// Clears the per user and client counter after a successful login. The
    /// per-account counter keeps running, so a guesser who owns one valid
    /// account cannot reset it.
    pub async fn succeeded(
        &self,
        guard: &str,
        uid: &str,
        client: Option<&ClientAddress>,
    ) -> Result<(), AuthError> {
        if let (Some(key), _) = Self::keys(guard, uid, client) {
            self.store.clear(&key).await.map_err(fail)?;
        }
        Ok(())
    }
}
