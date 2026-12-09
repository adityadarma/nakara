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
    fn on_new_span(
        &self,
        attributes: &tracing::span::Attributes<'_>,
        _: &tracing::Id,
        _: tracing_subscriber::layer::Context<'_, S>,
    ) {
        if attributes.metadata().target() != REQUEST_EVENTS {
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
        attributes.record(&mut Visitor(&mut fields));
        self.0.lock().unwrap().push(fields);
    }
}

#[test]
fn request_span_redacts_query_credentials() {
    use tracing_subscriber::layer::SubscriberExt;

    let fields = Fields::default();
    let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(fields.clone()));
    let _subscriber = tracing::dispatcher::set_default(&dispatch);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let response =
                handle(endpoint(), Container::new(), request("redaction-http-test")).await;
            assert_eq!(response.parts.status, StatusCode::OK);
            let spans = fields.0.lock().unwrap().clone();
            let span = spans
                .iter()
                .find(|fields| {
                    fields
                        .get("correlation_id")
                        .is_some_and(|id| id == "redaction-http-test")
                })
                .expect("request span captured");
            let visible = format!("{span:?}");
            assert!(!visible.contains("query-secret"), "{visible}");
            assert!(visible.contains("view=safe"), "{visible}");
            assert!(visible.contains("token=redacted"), "{visible}");
        });
}

#[tokio::test]
async fn accepts_safe_ids_and_replaces_unsafe_ones() {
    let response = handle(endpoint(), Container::new(), request("upstream_ABC-123")).await;
    assert_eq!(
        response.parts.headers[REQUEST_ID_HEADER],
        "upstream_ABC-123"
    );
    assert_eq!(&response.body[..], b"upstream_ABC-123");

    let response = handle(endpoint(), Container::new(), request("unsafe id secret")).await;
    let generated = response.parts.headers[REQUEST_ID_HEADER].to_str().unwrap();
    assert_ne!(generated, "unsafe id secret");
    assert!(generated.parse::<CorrelationId>().is_ok());
    assert_eq!(response.body, generated.as_bytes());
}
