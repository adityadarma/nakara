// Compiled as a child module to retain access to crate-private details.
use std::sync::Arc;

use crate::{
    Extension,
    contract::{Body, Request, StatusCode},
    dispatch::Dispatch,
};

use super::*;

fn endpoint() -> Endpoint {
    (|Extension(id): Extension<CorrelationId>| async move { id.to_string() }).endpoint()
}

fn request(id: &str) -> HttpRequest {
    let (parts, ()) = ::http::Request::builder()
        .uri("/id?token=query-secret&view=safe")
        .header(REQUEST_ID_HEADER, id)
        .body(())
        .unwrap()
        .into_parts();
    Request::new(parts, Body::new())
}

#[derive(Clone, Default)]
struct Fields(Arc<std::sync::Mutex<Vec<std::collections::BTreeMap<String, String>>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Fields {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != REQUEST_EVENTS {
            return;
        }
        struct Visitor<'a>(&'a mut std::collections::BTreeMap<String, String>);
        impl tracing::field::Visit for Visitor<'_> {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.insert(
                    field.name().to_owned(),
                    format!("{value:?}").trim_matches('"').to_owned(),
                );
            }
        }
        let mut fields = std::collections::BTreeMap::new();
        event.record(&mut Visitor(&mut fields));
        self.0.lock().unwrap().push(fields);
    }
}

#[test]
fn request_event_redacts_query_credentials() {
    use tracing_subscriber::layer::SubscriberExt;

    let fields = Fields::default();
    let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(fields.clone()));
    let _subscriber = tracing::dispatcher::set_default(&dispatch);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let response = handle(
                endpoint(),
                Container::new(),
                EventBus::new(),
                request("redaction-http-test"),
            )
            .await;
            assert_eq!(response.parts.status, StatusCode::OK);
            let events = fields.0.lock().unwrap().clone();
            assert_eq!(events.len(), 1, "{events:?}");
            let visible = format!("{:?}", events[0]);
            assert!(!visible.contains("query-secret"), "{visible}");
            assert!(visible.contains("view=safe"), "{visible}");
            assert!(visible.contains("token=redacted"), "{visible}");
            assert!(!visible.contains("correlation_id"), "{visible}");
        });
}

#[tokio::test]
async fn accepts_safe_ids_and_replaces_unsafe_ones() {
    let response = handle(
        endpoint(),
        Container::new(),
        EventBus::new(),
        request("upstream_ABC-123"),
    )
    .await;
    assert_eq!(
        response.parts.headers[REQUEST_ID_HEADER],
        "upstream_ABC-123"
    );
    assert_eq!(&response.body[..], b"upstream_ABC-123");

    let response = handle(
        endpoint(),
        Container::new(),
        EventBus::new(),
        request("unsafe id secret"),
    )
    .await;
    let generated = response.parts.headers[REQUEST_ID_HEADER].to_str().unwrap();
    assert_ne!(generated, "unsafe id secret");
    assert!(generated.parse::<CorrelationId>().is_ok());
    assert_eq!(response.body, generated.as_bytes());
}

#[derive(Clone, Default)]
struct Levels(Arc<std::sync::Mutex<Vec<(tracing::Level, String)>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Levels {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        struct Target(String);
        impl tracing::field::Visit for Target {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "request_target" {
                    self.0 = format!("{value:?}").trim_matches('"').to_owned();
                }
            }
        }
        if event.metadata().target() != REQUEST_EVENTS {
            return;
        }
        let mut target = Target(String::new());
        event.record(&mut target);
        self.0
            .lock()
            .unwrap()
            .push((*event.metadata().level(), target.0));
    }
}

fn completed_level(path: &str, status: StatusCode) -> Option<tracing::Level> {
    use tracing_subscriber::layer::SubscriberExt;

    let levels = Levels::default();
    let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(levels.clone()));
    let _subscriber = tracing::dispatcher::set_default(&dispatch);
    let endpoint = (move || async move { status }).endpoint();
    let (parts, ()) = ::http::Request::builder()
        .uri(path)
        .body(())
        .unwrap()
        .into_parts();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(handle(
            endpoint,
            Container::new(),
            EventBus::new(),
            Request::new(parts, Body::new()),
        ));
    let events = levels.0.lock().unwrap();
    assert_eq!(
        events.len(),
        1,
        "one completion event per request: {events:?}"
    );
    Some(events[0].0)
}

#[test]
fn completion_level_follows_the_status() {
    use tracing::Level;

    assert_eq!(completed_level("/a", StatusCode::OK), Some(Level::INFO));
    assert_eq!(completed_level("/a", StatusCode::FOUND), Some(Level::INFO));
    assert_eq!(
        completed_level("/a", StatusCode::UNAUTHORIZED),
        Some(Level::WARN)
    );
    assert_eq!(
        completed_level("/a", StatusCode::NOT_FOUND),
        Some(Level::WARN)
    );
    assert_eq!(
        completed_level("/a", StatusCode::INTERNAL_SERVER_ERROR),
        Some(Level::ERROR)
    );
}

#[test]
fn probes_are_logged_at_debug_unless_they_fail() {
    use tracing::Level;

    assert_eq!(
        completed_level("/health", StatusCode::OK),
        Some(Level::DEBUG)
    );
    assert_eq!(
        completed_level("/up?probe=1", StatusCode::OK),
        Some(Level::DEBUG)
    );
    assert_eq!(
        completed_level("/health", StatusCode::SERVICE_UNAVAILABLE),
        Some(Level::ERROR)
    );
}

fn collect(events: &EventBus<HttpEvent>) -> Arc<std::sync::Mutex<Vec<HttpEvent>>> {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    events.listen(move |event| sink.lock().unwrap().push(event.clone()));
    seen
}

#[tokio::test]
async fn request_events_report_status_duration_and_a_redacted_target() {
    let events = EventBus::new();
    let seen = collect(&events);
    let response = handle(
        endpoint(),
        Container::new(),
        events,
        request("event-test-1"),
    )
    .await;

    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    let HttpEvent::Started(started) = &seen[0] else {
        panic!("expected Started, got {:?}", seen[0]);
    };
    assert_eq!(started.method, ::http::Method::GET);
    assert_eq!(started.correlation_id.as_str(), "event-test-1");
    assert_eq!(
        response.parts.headers[REQUEST_ID_HEADER],
        started.correlation_id.as_str()
    );
    let HttpEvent::Completed {
        request, status, ..
    } = &seen[1]
    else {
        panic!("expected Completed, got {:?}", seen[1]);
    };
    assert_eq!(request, started);
    assert_eq!(*status, 200);
    assert_eq!(seen[1].request().target, started.target);
    let text = format!("{seen:?}");
    assert!(!text.contains("query-secret"), "{text}");
    assert!(text.contains("view=safe"), "{text}");
}

#[tokio::test]
async fn a_disabled_event_bus_delivers_nothing() {
    let events = EventBus::new();
    let seen = collect(&events);
    events.set_enabled(false);
    handle(
        endpoint(),
        Container::new(),
        events,
        request("event-test-2"),
    )
    .await;
    assert!(seen.lock().unwrap().is_empty());
}
