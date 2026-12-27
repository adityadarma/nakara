//! Request rate limiting as route middleware.
//!
//! ```ignore
//! router.post("/login", login).middleware(throttle(5, 1)); // 5 requests per minute
//! kernel.append_to_group("api", Throttle::new(60, 1).name("api").middleware());
//! ```

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    HttpError, HttpMiddleware, IntoResponse, Next,
    contract::{ClientAddress, HeaderName, HeaderValue, HttpRequest, HttpResponse, header},
};

pub type ThrottleFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// The counter of one key after a request was counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Requests counted in the current window, including this one.
    pub count: u64,
    /// Seconds until the window ends and the count restarts.
    pub reset_in: u64,
}

/// Counters behind `Throttle` and the login throttling of
/// `nakara-authentication`. `MemoryThrottleStore` serves one process; with
/// several servers, implement this over a shared store such as Redis.
pub trait ThrottleStore: Send + Sync + 'static {
    /// Counts one request under `key`. The first request opens a window of
    /// `decay_seconds`; the count restarts when the window ends.
    fn hit<'a>(&'a self, key: &'a str, decay_seconds: u64) -> ThrottleFuture<'a, Hit>;

    /// The live counter of `key` without counting; `None` when no window is
    /// open.
    fn attempts<'a>(&'a self, key: &'a str) -> ThrottleFuture<'a, Option<Hit>>;

    /// Forgets the counter of `key`.
    fn clear<'a>(&'a self, key: &'a str) -> ThrottleFuture<'a, ()>;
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

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

impl ThrottleStore for MemoryThrottleStore {
    fn hit<'a>(&'a self, key: &'a str, decay_seconds: u64) -> ThrottleFuture<'a, Hit> {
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
            Ok(Hit {
                count: entry.0,
                reset_in: (entry.1 - at).max(1) as u64,
            })
        })
    }

    fn attempts<'a>(&'a self, key: &'a str) -> ThrottleFuture<'a, Option<Hit>> {
        Box::pin(async move {
            let at = now();
            Ok(self
                .entries()
                .get(key)
                .filter(|(_, until)| *until > at)
                .map(|(count, until)| Hit {
                    count: *count,
                    reset_in: (*until - at) as u64,
                }))
        })
    }

    fn clear<'a>(&'a self, key: &'a str) -> ThrottleFuture<'a, ()> {
        Box::pin(async move {
            self.entries().remove(key);
            Ok(())
        })
    }
}

type KeyFn = Arc<dyn Fn(&HttpRequest) -> Option<String> + Send + Sync>;

/// At most `max_attempts` requests per client in a window. A request over the
/// limit gets 429 with `Retry-After`; every response carries
/// `X-RateLimit-Limit` and `X-RateLimit-Remaining`.
///
/// The counter is shared by every route the middleware is attached to, so
/// one `Throttle` on a group limits the group as a whole. Counters live in the
/// store under `<name>|<key>`; with a shared store, give different limits
/// different `name`s. The default name is `<max>:<seconds>`.
///
/// The default key is the `ClientAddress` the adapter sets. A request without
/// a key is not limited, so an embedded application without addresses is
/// never locked out. If the store fails the request goes through and the
/// failure is logged: a broken counter must not take the site down.
#[derive(Clone)]
pub struct Throttle {
    name: String,
    max_attempts: u32,
    decay_seconds: u64,
    store: Arc<dyn ThrottleStore>,
    key: KeyFn,
}

impl Throttle {
    /// `max_attempts` requests every `decay_minutes`, like Laravel's
    /// `throttle:60,1`. Zero is raised to one.
    pub fn new(max_attempts: u32, decay_minutes: u64) -> Self {
        Self::per_seconds(max_attempts, decay_minutes.saturating_mul(60))
    }

    /// `max_attempts` requests every `decay_seconds`. Zero is raised to one.
    pub fn per_seconds(max_attempts: u32, decay_seconds: u64) -> Self {
        let max_attempts = max_attempts.max(1);
        let decay_seconds = decay_seconds.max(1);
        Self {
            name: format!("{max_attempts}:{decay_seconds}"),
            max_attempts,
            decay_seconds,
            store: Arc::new(MemoryThrottleStore::new()),
            key: Arc::new(|request| {
                request
                    .parts
                    .extensions
                    .get::<ClientAddress>()
                    .map(|client| client.0.clone())
            }),
        }
    }

    /// Separates this limit's counters from other limits in a shared store.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Where counters live. Defaults to a `MemoryThrottleStore` of its own.
    pub fn store(mut self, store: Arc<dyn ThrottleStore>) -> Self {
        self.store = store;
        self
    }

    /// Who the limit counts, for example a user id or an API key header.
    /// `None` leaves the request unlimited. The key is stored as it is, so
    /// keep it short and never put a secret in it.
    pub fn by(
        mut self,
        key: impl Fn(&HttpRequest) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.key = Arc::new(key);
        self
    }

    /// The middleware, named `throttle` for `#[skip_middleware("throttle")]`.
    pub fn middleware(self) -> HttpMiddleware {
        let throttle = Arc::new(self);
        HttpMiddleware::new(move |request, next| {
            let throttle = throttle.clone();
            async move { throttle.handle(request, next).await }
        })
        .named("throttle")
    }

    async fn handle(&self, request: HttpRequest, next: Next) -> HttpResponse {
        let Some(who) = (self.key)(&request) else {
            return next.run(request).await;
        };
        let key = format!("{}|{who}", self.name);
        let hit = match self.store.hit(&key, self.decay_seconds).await {
            Ok(hit) => hit,
            Err(error) => {
                tracing::error!(
                    error = %nakara_core::telemetry::redact_text(&error),
                    "throttle store failed; request not limited"
                );
                return next.run(request).await;
            }
        };
        let limit = u64::from(self.max_attempts);
        if hit.count > limit {
            let mut response =
                HttpError::TooManyRequests("too many requests".into()).into_response();
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(hit.reset_in));
            Self::report(&mut response, limit, 0);
            return response;
        }
        let mut response = next.run(request).await;
        Self::report(&mut response, limit, limit - hit.count);
        response
    }

    /// Sets the rate limit headers. Limits stack, and the innermost runs
    /// first, so a header already on the response is kept when it has fewer
    /// requests left: the client sees the limit it will hit first.
    fn report(response: &mut HttpResponse, limit: u64, remaining: u64) {
        let headers = response.headers_mut();
        let reported = headers
            .get("x-ratelimit-remaining")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());
        if reported.is_some_and(|reported| reported <= remaining) {
            return;
        }
        headers.insert(
            HeaderName::from_static("x-ratelimit-limit"),
            HeaderValue::from(limit),
        );
        headers.insert(
            HeaderName::from_static("x-ratelimit-remaining"),
            HeaderValue::from(remaining),
        );
    }
}

/// `max_attempts` requests per client every `decay_minutes`, counted per
/// middleware instance in this process. See `Throttle` for the options.
pub fn throttle(max_attempts: u32, decay_minutes: u64) -> HttpMiddleware {
    Throttle::new(max_attempts, decay_minutes).middleware()
}

#[cfg(test)]
#[path = "../tests/unit/throttle.rs"]
mod tests;
