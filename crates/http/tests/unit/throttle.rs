// Compiled as a child module to retain access to crate-private details.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use nakara_core::Application;

use super::*;
use crate::{
    AppRouter, HttpApplication, HttpKernel, Routes,
    contract::{Body, Request, StatusCode},
};

fn request(path: &str, client: Option<&str>) -> HttpRequest {
    let mut builder = ::http::Request::builder().uri(path);
    if let Some(client) = client {
        builder = builder.extension(ClientAddress(client.to_owned()));
    }
    let (parts, ()) = builder.body(()).unwrap().into_parts();
    Request::new(parts, Body::new())
}

fn with_api_key(path: &str, key: &str) -> HttpRequest {
    let (parts, ()) = ::http::Request::builder()
        .uri(path)
        .header("x-api-key", key)
        .body(())
        .unwrap()
        .into_parts();
    Request::new(parts, Body::new())
}

/// `/api/a` and `/api/b` share one limit through their group; `/open` has none.
struct Limited(Throttle);

impl Routes for Limited {
    fn routes(&self, router: &mut AppRouter) {
        router
            .group("/api", |api| {
                api.get("/a", || async { "a" });
                api.get("/b", || async { "b" });
            })
            .middleware(self.0.clone().middleware());
        router.get("/open", || async { "open" });
    }
}

async fn serve(throttle: Throttle) -> HttpApplication {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .route(Limited(throttle))
        .into_application()
        .await
        .unwrap()
}

#[tokio::test]
async fn requests_over_the_limit_get_429_with_retry_after() {
    let application = serve(Throttle::new(2, 1)).await;
    for remaining in ["1", "0"] {
        let response = application
            .handle(request("/api/a", Some("10.0.0.1")))
            .await;
        assert_eq!(response.parts.status, StatusCode::OK);
        assert_eq!(response.parts.headers["x-ratelimit-limit"], "2");
        assert_eq!(response.parts.headers["x-ratelimit-remaining"], remaining);
    }
    let response = application
        .handle(request("/api/a", Some("10.0.0.1")))
        .await;
    assert_eq!(response.parts.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.parts.headers["x-ratelimit-remaining"], "0");
    let wait: u64 = response.parts.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    application.shutdown();
}

#[tokio::test]
async fn routes_of_one_group_share_the_counter_and_other_routes_are_free() {
    let application = serve(Throttle::new(2, 1)).await;
    let client = Some("10.0.0.1");
    assert_eq!(
        application
            .handle(request("/api/a", client))
            .await
            .parts
            .status,
        StatusCode::OK
    );
    assert_eq!(
        application
            .handle(request("/api/b", client))
            .await
            .parts
            .status,
        StatusCode::OK
    );
    assert_eq!(
        application
            .handle(request("/api/a", client))
            .await
            .parts
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    for _ in 0..5 {
        let response = application.handle(request("/open", client)).await;
        assert_eq!(response.parts.status, StatusCode::OK);
        assert!(!response.parts.headers.contains_key("x-ratelimit-limit"));
    }
    application.shutdown();
}

#[tokio::test]
async fn clients_are_counted_separately() {
    let application = serve(Throttle::new(1, 1)).await;
    let status = |client| {
        let application = &application;
        async move {
            application
                .handle(request("/api/a", Some(client)))
                .await
                .parts
                .status
        }
    };
    assert_eq!(status("10.0.0.1").await, StatusCode::OK);
    assert_eq!(status("10.0.0.1").await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(status("10.0.0.2").await, StatusCode::OK);
    application.shutdown();
}

#[tokio::test]
async fn a_request_without_a_client_address_is_not_limited() {
    let application = serve(Throttle::new(1, 1)).await;
    for _ in 0..5 {
        let response = application.handle(request("/api/a", None)).await;
        assert_eq!(response.parts.status, StatusCode::OK);
        assert!(!response.parts.headers.contains_key("x-ratelimit-limit"));
    }
    application.shutdown();
}

#[tokio::test]
async fn the_key_can_come_from_the_request() {
    let throttle = Throttle::new(1, 1).by(|request| {
        request
            .parts
            .headers
            .get("x-api-key")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    });
    let application = serve(throttle).await;
    let status = |key| {
        let application = &application;
        async move {
            application
                .handle(with_api_key("/api/a", key))
                .await
                .parts
                .status
        }
    };
    assert_eq!(status("alpha").await, StatusCode::OK);
    assert_eq!(status("alpha").await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(status("beta").await, StatusCode::OK);
    // No client address and no header: not limited.
    assert_eq!(
        application
            .handle(request("/api/a", None))
            .await
            .parts
            .status,
        StatusCode::OK
    );
    application.shutdown();
}

#[tokio::test]
async fn zero_limits_are_raised_to_one() {
    let application = serve(Throttle::new(0, 1)).await;
    let first = application
        .handle(request("/api/a", Some("10.0.0.1")))
        .await;
    assert_eq!(first.parts.status, StatusCode::OK);
    assert_eq!(first.parts.headers["x-ratelimit-limit"], "1");
    let second = application
        .handle(request("/api/a", Some("10.0.0.1")))
        .await;
    assert_eq!(second.parts.status, StatusCode::TOO_MANY_REQUESTS);
    application.shutdown();
}

#[derive(Default)]
struct Recording(Mutex<Vec<(String, u64)>>);

impl ThrottleStore for Recording {
    fn attempts<'a>(&'a self, _: &'a str) -> ThrottleFuture<'a, Option<Hit>> {
        Box::pin(async { Ok(None) })
    }

    fn clear<'a>(&'a self, _: &'a str) -> ThrottleFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn hit<'a>(&'a self, key: &'a str, decay_seconds: u64) -> ThrottleFuture<'a, Hit> {
        self.0.lock().unwrap().push((key.to_owned(), decay_seconds));
        Box::pin(async {
            Ok(Hit {
                count: 1,
                reset_in: 1,
            })
        })
    }
}

#[tokio::test]
async fn counters_are_keyed_by_name_and_client_in_the_store() {
    let store = Arc::new(Recording::default());
    let throttle = Throttle::new(5, 2).name("login").store(store.clone());
    let application = serve(throttle).await;
    application
        .handle(request("/api/a", Some("10.0.0.1")))
        .await;
    assert_eq!(
        *store.0.lock().unwrap(),
        [("login|10.0.0.1".to_owned(), 120)]
    );

    let store = Arc::new(Recording::default());
    let application = serve(Throttle::per_seconds(5, 30).store(store.clone())).await;
    application
        .handle(request("/api/a", Some("10.0.0.1")))
        .await;
    assert_eq!(*store.0.lock().unwrap(), [("5:30|10.0.0.1".to_owned(), 30)]);
    application.shutdown();
}

struct Broken(AtomicUsize);

impl ThrottleStore for Broken {
    fn attempts<'a>(&'a self, _: &'a str) -> ThrottleFuture<'a, Option<Hit>> {
        Box::pin(async { Err("store is down".to_owned()) })
    }

    fn clear<'a>(&'a self, _: &'a str) -> ThrottleFuture<'a, ()> {
        Box::pin(async { Err("store is down".to_owned()) })
    }

    fn hit<'a>(&'a self, _: &'a str, _: u64) -> ThrottleFuture<'a, Hit> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err("store is down".to_owned()) })
    }
}

#[tokio::test]
async fn a_failing_store_lets_requests_through() {
    let store = Arc::new(Broken(AtomicUsize::new(0)));
    let application = serve(Throttle::new(1, 1).store(store.clone())).await;
    for _ in 0..3 {
        let response = application
            .handle(request("/api/a", Some("10.0.0.1")))
            .await;
        assert_eq!(response.parts.status, StatusCode::OK);
    }
    assert_eq!(store.0.load(Ordering::SeqCst), 3);
    application.shutdown();
}

#[tokio::test]
async fn memory_store_peeks_without_counting_and_clears() {
    let store = MemoryThrottleStore::new();
    assert_eq!(store.attempts("a").await.unwrap(), None);
    store.hit("a", 60).await.unwrap();
    store.hit("a", 60).await.unwrap();
    let peeked = store.attempts("a").await.unwrap().unwrap();
    assert_eq!(peeked.count, 2);
    assert!((1..=60).contains(&peeked.reset_in));
    assert_eq!(store.attempts("a").await.unwrap().unwrap().count, 2);
    store.clear("a").await.unwrap();
    assert_eq!(store.attempts("a").await.unwrap(), None);
    assert_eq!(store.hit("a", 60).await.unwrap().count, 1);
}

#[tokio::test]
async fn memory_store_counts_per_key_and_restarts_after_the_window() {
    let store = MemoryThrottleStore::new();
    assert_eq!(store.hit("a", 1).await.unwrap().count, 1);
    assert_eq!(store.hit("a", 1).await.unwrap().count, 2);
    let other = store.hit("b", 60).await.unwrap();
    assert_eq!(other.count, 1);
    assert!((1..=60).contains(&other.reset_in));

    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    assert_eq!(store.hit("a", 1).await.unwrap().count, 1);
    assert_eq!(store.hit("b", 60).await.unwrap().count, 2);
}

/// A limit on the group and a stricter one on a single route.
struct Stacked;

impl Routes for Stacked {
    fn routes(&self, router: &mut AppRouter) {
        router
            .group("/api", |api| {
                api.get("/strict", || async { "strict" })
                    .middleware(Throttle::new(2, 1).name("route").middleware());
                api.get("/loose", || async { "loose" });
            })
            .middleware(Throttle::new(10, 1).name("group").middleware());
    }
}

#[tokio::test]
async fn stacked_limits_report_the_one_closest_to_running_out() {
    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .route(Stacked)
        .into_application()
        .await
        .unwrap();
    let client = Some("10.0.0.1");
    for remaining in ["1", "0"] {
        let response = application.handle(request("/api/strict", client)).await;
        assert_eq!(response.parts.status, StatusCode::OK);
        assert_eq!(response.parts.headers["x-ratelimit-limit"], "2");
        assert_eq!(response.parts.headers["x-ratelimit-remaining"], remaining);
    }
    let response = application.handle(request("/api/strict", client)).await;
    assert_eq!(response.parts.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.parts.headers["x-ratelimit-limit"], "2");
    assert_eq!(response.parts.headers["x-ratelimit-remaining"], "0");

    // The group counted all three requests above, so this one leaves 6.
    let response = application.handle(request("/api/loose", client)).await;
    assert_eq!(response.parts.status, StatusCode::OK);
    assert_eq!(response.parts.headers["x-ratelimit-limit"], "10");
    assert_eq!(response.parts.headers["x-ratelimit-remaining"], "6");
    application.shutdown();
}
