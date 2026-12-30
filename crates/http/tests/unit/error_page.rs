// Compiled as a child module to retain access to crate-private details.
use nakara_core::Application;
use serde_json::json;

use super::*;
use crate::contract::{Body, Request};
use crate::{AppRouter, HttpError, HttpKernel, HttpResult, IntoResponse, Routes};

struct Failing;

impl Routes for Failing {
    fn routes(&self, router: &mut AppRouter) {
        router.get("/bad", || async {
            HttpResult::<&str>::Err(HttpError::BadRequest("bad input".into()))
        });
        router.get("/unauthorized", || async {
            HttpResult::<&str>::Err(HttpError::Unauthorized("sign in".into()))
        });
        router.get("/forbidden", || async {
            HttpResult::<&str>::Err(HttpError::Forbidden("not yours".into()))
        });
        router.get("/conflict", || async {
            HttpResult::<&str>::Err(HttpError::Conflict("taken".into()))
        });
        router.get("/invalid", || async {
            HttpResult::<&str>::Err(HttpError::Validation(json!({ "email": ["is required"] })))
        });
        router.get("/limited", || async {
            HttpResult::<&str>::Err(HttpError::TooManyRequests("slow down".into()))
        });
        router.get("/boom", || async {
            HttpResult::<&str>::Err(HttpError::internal("secret database detail"))
        });
        router.get("/ok", || async { "fine" });
        router.get("/custom", || async {
            let mut response = HttpError::Forbidden("nope".into()).into_response();
            response.body = bytes::Bytes::from_static(b"{\"mine\":true}");
            response
        });
    }
}

fn request(path: &str, accept: Option<&str>) -> crate::contract::HttpRequest {
    let mut builder = ::http::Request::builder().uri(path);
    if let Some(accept) = accept {
        builder = builder.header("accept", accept);
    }
    let (parts, ()) = builder.body(()).unwrap().into_parts();
    Request::new(parts, Body::new())
}

async fn service(kernel: impl FnOnce(HttpKernel) -> HttpKernel) -> crate::HttpService {
    let app = Application::builder().build().await.unwrap();
    kernel(HttpKernel::new(app).route(Failing))
        .into_application()
        .await
        .unwrap()
        .service()
}

fn json_of(response: &crate::contract::HttpResponse) -> serde_json::Value {
    serde_json::from_slice(&response.body).unwrap()
}

fn text(response: &crate::contract::HttpResponse) -> String {
    String::from_utf8(response.body.to_vec()).unwrap()
}

fn content_type(response: &crate::contract::HttpResponse) -> &str {
    response.parts.headers[CONTENT_TYPE].to_str().unwrap()
}

#[tokio::test]
async fn without_an_application_hook_the_json_stays_raw() {
    let service = service(|kernel| kernel).await;
    for (path, status, body) in [
        ("/bad", 400, json!({"error":{"message":"bad input"}})),
        ("/unauthorized", 401, json!({"error":{"message":"sign in"}})),
        ("/forbidden", 403, json!({"error":{"message":"not yours"}})),
        (
            "/missing",
            404,
            json!({"error":{"message":"route not found"}}),
        ),
        ("/conflict", 409, json!({"error":{"message":"taken"}})),
        (
            "/invalid",
            422,
            json!({"message":"validation failed","errors":{"email":["is required"]}}),
        ),
        ("/limited", 429, json!({"error":{"message":"slow down"}})),
        (
            "/boom",
            500,
            json!({"error":{"message":"internal server error"}}),
        ),
    ] {
        let response = service.call(request(path, Some("application/json"))).await;
        assert_eq!(response.parts.status.as_u16(), status, "{path}");
        assert_eq!(content_type(&response), "application/json", "{path}");
        assert_eq!(json_of(&response), body, "{path}");
    }
    let response = service.call(request("/ok", None)).await;
    assert_eq!(text(&response), "fine");
}

#[tokio::test]
async fn a_browser_gets_one_page_per_status() {
    let service = service(|kernel| kernel).await;
    for (path, status, words) in [
        ("/bad", 400, "could not be understood"),
        ("/unauthorized", 401, "sign in"),
        ("/forbidden", 403, "not allowed"),
        ("/missing", 404, "Page not found"),
        ("/conflict", 409, "conflicts"),
        ("/invalid", 422, "Unprocessable Entity"),
        ("/limited", 429, "Too many requests"),
        ("/boom", 500, "went wrong"),
    ] {
        let response = service
            .call(request(
                path,
                Some("text/html,application/xhtml+xml;q=0.9,*/*;q=0.8"),
            ))
            .await;
        assert_eq!(response.parts.status.as_u16(), status, "{path}");
        assert_eq!(
            content_type(&response),
            "text/html; charset=utf-8",
            "{path}"
        );
        let page = text(&response);
        assert!(page.contains(words), "{path}: {page}");
        assert!(page.contains(&status.to_string()), "{path}: {page}");
        assert!(
            !page.contains('%'),
            "a placeholder is left in {path}: {page}"
        );
    }
}

#[test]
fn the_gateway_statuses_have_their_own_pages() {
    for (status, words) in [(503, "unavailable"), (504, "too long")] {
        let status = StatusCode::from_u16(status).unwrap();
        let finished = finish(
            json_error(status, json!({"error":{"message":"down"}})),
            &Container::new(),
            Some(&HeaderValue::from_static("text/html")),
            &Method::GET,
            "/x",
        );
        assert_eq!(finished.parts.status, status);
        let page = text(&finished);
        assert!(page.contains(words), "{page}");
        assert!(!page.contains('%'), "{page}");
    }
}

#[tokio::test]
async fn a_page_never_shows_the_internal_cause() {
    let service = service(|kernel| kernel).await;
    let response = service.call(request("/boom", Some("text/html"))).await;
    assert!(!text(&response).contains("secret database detail"));
}

#[tokio::test]
async fn a_status_without_its_own_page_gets_the_generic_one() {
    let (status, body) = (StatusCode::IM_A_TEAPOT, json!({"error":{"message":"tea"}}));
    let raw = json_error(status, body);
    let finished = finish(
        raw,
        &Container::new(),
        Some(&HeaderValue::from_static("text/html")),
        &Method::GET,
        "/tea",
    );
    assert_eq!(finished.parts.status, StatusCode::IM_A_TEAPOT);
    let page = text(&finished);
    assert!(
        page.contains("418") && page.contains("I'm a teapot"),
        "{page}"
    );
}

#[tokio::test]
async fn json_clients_never_get_html() {
    let service = service(|kernel| kernel).await;
    for accept in [
        None,
        Some("*/*"),
        Some("application/json"),
        Some("text/html, application/json"),
    ] {
        let response = service.call(request("/forbidden", accept)).await;
        assert_eq!(content_type(&response), "application/json", "{accept:?}");
    }
}

#[tokio::test]
async fn the_application_reshapes_the_raw_json_in_one_place() {
    let service = service(|kernel| {
        kernel.error_json(|error| {
            json!({
                "success": false,
                "code": error.status.as_u16(),
                "path": error.path,
                "detail": error.body,
            })
        })
    })
    .await;

    let response = service.call(request("/forbidden", None)).await;
    assert_eq!(response.parts.status, StatusCode::FORBIDDEN);
    assert_eq!(content_type(&response), "application/json");
    assert_eq!(
        json_of(&response),
        json!({
            "success": false,
            "code": 403,
            "path": "/forbidden",
            "detail": {"error":{"message":"not yours"}},
        })
    );

    let missing = service.call(request("/missing", None)).await;
    assert_eq!(missing.parts.status, StatusCode::NOT_FOUND);
    assert_eq!(json_of(&missing)["code"], 404);

    let invalid = service.call(request("/invalid", None)).await;
    assert_eq!(
        json_of(&invalid)["detail"]["errors"]["email"][0],
        "is required"
    );

    let ok = service.call(request("/ok", None)).await;
    assert_eq!(text(&ok), "fine");
}

#[tokio::test]
async fn the_hook_does_not_change_the_html_page() {
    let service = service(|kernel| kernel.error_json(|_| json!({"changed": true}))).await;
    let response = service.call(request("/missing", Some("text/html"))).await;
    assert_eq!(content_type(&response), "text/html; charset=utf-8");
    assert!(text(&response).contains("Page not found"));
}

#[tokio::test]
async fn a_body_that_a_middleware_already_changed_is_left_alone() {
    let service = service(|kernel| kernel.error_json(|_| json!({"changed": true}))).await;
    let response = service.call(request("/custom", None)).await;
    assert_eq!(response.parts.status, StatusCode::FORBIDDEN);
    assert_eq!(json_of(&response), json!({"mine": true}));
}

#[tokio::test]
async fn the_application_page_replaces_the_built_in_one() {
    let mut container = Container::new();
    container.bind(ErrorTemplates::new(|status, message| {
        (status == StatusCode::NOT_FOUND).then(|| format!("custom {} {message}", status.as_u16()))
    }));
    let missing = finish(
        json_error(StatusCode::NOT_FOUND, json!({"error":{"message":"gone"}})),
        &container,
        Some(&HeaderValue::from_static("text/html")),
        &Method::GET,
        "/x",
    );
    assert_eq!(text(&missing), "custom 404 gone");
    assert_eq!(content_type(&missing), "text/html; charset=utf-8");

    let forbidden = finish(
        json_error(StatusCode::FORBIDDEN, json!({"error":{"message":"no"}})),
        &container,
        Some(&HeaderValue::from_static("text/html")),
        &Method::GET,
        "/x",
    );
    assert!(text(&forbidden).contains("not allowed"));
}

#[tokio::test]
async fn headers_of_the_error_survive() {
    let mut headers = crate::contract::HeaderMap::new();
    headers.insert("retry-after", HeaderValue::from_static("30"));
    let response = HttpError::TooManyRequests("slow".into())
        .with_headers(headers)
        .into_response();
    let finished = finish(
        response,
        &Container::new(),
        Some(&HeaderValue::from_static("text/html")),
        &Method::GET,
        "/x",
    );
    assert_eq!(finished.parts.headers["retry-after"], "30");
    assert_eq!(finished.parts.status, StatusCode::TOO_MANY_REQUESTS);
}
