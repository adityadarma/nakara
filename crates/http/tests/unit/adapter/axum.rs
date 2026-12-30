// Compiled as a child module to retain access to crate-private details.
use nakara_core::Application;
use tower::ServiceExt;

use super::*;
use crate::{AppRouter, HttpKernel, REQUEST_ID_HEADER, Routes};

struct Echo;
impl Routes for Echo {
    fn routes(&self, router: &mut AppRouter) {
        router.post(
            "/echo",
            |crate::Json(value): crate::Json<serde_json::Value>| async move { crate::Json(value) },
        );
    }
}

async fn router() -> (crate::HttpApplication, Router) {
    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .route(Echo)
        .into_application()
        .await
        .unwrap();
    let router = AxumAdapter::router(application.service());
    (application, router)
}

#[tokio::test]
async fn forwards_requests_and_responses_through_the_service() {
    let (application, router) = router().await;
    let response = router
        .oneshot(
            ::http::Request::builder()
                .method("POST")
                .uri("/echo")
                .header(REQUEST_ID_HEADER, "adapter-test")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"ok":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), ::http::StatusCode::OK);
    assert_eq!(response.headers()[REQUEST_ID_HEADER], "adapter-test");
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body[..], br#"{"ok":true}"#);
    application.shutdown();
}

#[tokio::test]
async fn rejects_bodies_over_the_limit() {
    let (application, router) = router().await;
    let response = router
        .oneshot(
            ::http::Request::builder()
                .method("POST")
                .uri("/echo")
                .body(Body::from(vec![b' '; DEFAULT_BODY_LIMIT + 1]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), ::http::StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(response.headers()["content-type"], "application/json");
    let body = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"error":{"message":"request body too large"}})
    );
    application.shutdown();
}
