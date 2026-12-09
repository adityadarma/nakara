//! Opt-in task-scoped query counting and repeated-query warnings.
//!
//! SQL text and bound values are never emitted or retained.

use std::{
    collections::HashMap,
    future::Future,
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub struct QueryObserver {
    state: Arc<Mutex<State>>,
    repeated_query_threshold: usize,
}

#[derive(Debug, Default)]
struct State {
    total: usize,
    fingerprints: HashMap<u64, usize>,
}

tokio::task_local! {
    static CURRENT: QueryObserver;
}

impl Default for QueryObserver {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryObserver {
    /// Warn after one query shape executes three times in a scope.
    pub fn new() -> Self {
        Self::warn_after(3)
    }

    pub fn warn_after(repeated_query_threshold: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
            repeated_query_threshold: repeated_query_threshold.max(2),
        }
    }

    /// Runs a request, job, or test inside this observation scope.
    pub async fn scope<T>(&self, future: impl Future<Output = T>) -> T {
        CURRENT.scope(self.clone(), future).await
    }

    pub fn query_count(&self) -> usize {
        self.state
            .lock()
            .expect("query observer lock poisoned")
            .total
    }

    pub fn repeated_count(&self) -> usize {
        self.state
            .lock()
            .expect("query observer lock poisoned")
            .fingerprints
            .values()
            .filter(|count| **count > 1)
            .map(|count| count - 1)
            .sum()
    }
}

/// HTTP middleware that observes every request's queries and warns about
/// repeated query shapes (`nakara.database.n_plus_one`). Opt in with
/// `HttpMiddleware::new(nakara::database::observe_queries_http)`.
#[cfg(feature = "http")]
pub async fn observe_queries_http(
    request: nakara_http::contract::HttpRequest,
    next: nakara_http::Next,
) -> nakara_http::Response {
    QueryObserver::new().scope(next.run(request)).await
}

pub(crate) fn observe_query(sql: &str) {
    let _ = CURRENT.try_with(|observer| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        sql.hash(&mut hasher);
        let fingerprint = hasher.finish();
        let mut state = observer.state.lock().expect("query observer lock poisoned");
        state.total += 1;
        let executions = {
            let count = state.fingerprints.entry(fingerprint).or_default();
            *count += 1;
            *count
        };
        if executions == observer.repeated_query_threshold {
            tracing::warn!(
                target: "nakara.database.n_plus_one",
                query_fingerprint = fingerprint,
                executions,
                total_queries = state.total,
                "repeated database query detected; consider eager loading relations"
            );
        }
    });
}
