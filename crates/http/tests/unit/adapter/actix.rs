// Compiled as a child module to retain access to crate-private details.
use actix_web::{App, test};
use nakara_core::Application;

use super::*;
use crate::{AppRouter, HttpKernel, REQUEST_ID_HEADER, Routes};

struct Echo;
impl Routes for Echo {
    fn routes(&self, router: &mut AppRouter) {
        router.post(
            "/echo",
            |crate::Json(value): crate::Json<serde_json::Value>| async move { crate::Json(value) },
        );
        router.get("/ping", || async { "pong" });
        router.get(
            "/users/{id}",
            |crate::Path(id): crate::Path<i64>| async move { id.to_string() },
        );
    }
}

async fn application() -> crate::HttpApplication {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .route(Echo)
        .into_application()
        .await
        .unwrap()
}

#[actix_web::test]
async fn forwards_requests_and_responses_through_the_service() {
    let application = application().await;
    let app =
        test::init_service(App::new().configure(ActixAdapter::configure(application.service())))
            .await;
    let response = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/echo")
            .insert_header((REQUEST_ID_HEADER, "actix-test"))
            .insert_header(("content-type", "application/json"))
            .set_payload(r#"{"ok":true}"#)
            .to_request(),
    )
    .await;
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers().get(REQUEST_ID_HEADER).unwrap(),
        "actix-test"
    );
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/json"
    );
    let body = test::read_body(response).await;
    assert_eq!(&body[..], br#"{"ok":true}"#);
    application.shutdown();
}

#[actix_web::test]
async fn routes_parameters_misses_and_methods_behave_like_the_core() {
    let application = application().await;
    let app =
        test::init_service(App::new().configure(ActixAdapter::configure(application.service())))
            .await;
    let response =
        test::call_service(&app, test::TestRequest::get().uri("/users/42").to_request()).await;
    assert_eq!(response.status(), 200);
    assert_eq!(&test::read_body(response).await[..], b"42");
    let response =
        test::call_service(&app, test::TestRequest::get().uri("/nope").to_request()).await;
    assert_eq!(response.status(), 404);
    let response =
        test::call_service(&app, test::TestRequest::post().uri("/ping").to_request()).await;
    assert_eq!(response.status(), 405);
    assert_eq!(response.headers().get("allow").unwrap(), "GET, HEAD");
    application.shutdown();
}

#[actix_web::test]
async fn rejects_bodies_over_the_limit() {
    let application = application().await;
    let app =
        test::init_service(App::new().configure(ActixAdapter::configure(application.service())))
            .await;
    let response = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/echo")
            .insert_header(("content-type", "application/json"))
            .set_payload(vec![b' '; DEFAULT_BODY_LIMIT + 1])
            .to_request(),
    )
    .await;
    assert_eq!(response.status(), 413);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/json"
    );
    application.shutdown();
}

#[actix_web::test]
async fn reports_its_name() {
    assert_eq!(ActixAdapter.name(), "actix");
}
