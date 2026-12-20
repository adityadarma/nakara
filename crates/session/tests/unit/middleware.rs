// Compiled as a child module to retain access to crate-private details.
use nakara_core::Application;
use nakara_http::{
    AppRouter, HttpApplication, HttpKernel, HttpMiddleware, Routes,
    contract::{Body, Request, StatusCode, header},
};

use super::*;
use crate::{CSRF_HEADER, CsrfToken, SessionConfig, SessionDriverConfig, VerifiedCsrf};

struct Fixture;

impl Routes for Fixture {
    fn routes(&self, router: &mut AppRouter) {
        router.get("/token", |CsrfToken(token): CsrfToken| async move { token });
        router.post("/visit", |session: Session| async move {
            let visits = session.get::<u32>("visits").unwrap_or(0) + 1;
            session.put("visits", visits).unwrap();
            visits.to_string()
        });
        router.post("/plain", || async { "ok" });
        router.post("/strict", |_: VerifiedCsrf| async { "ok" });
        router.get("/", |_: Session| async { "unreachable" });
    }
}

/// The application under test; `middleware` is applied in execution order.
async fn application(container: Container, middleware: Vec<HttpMiddleware>) -> HttpApplication {
    let app = Application::builder().build().await.unwrap();
    middleware
        .into_iter()
        .fold(
            HttpKernel::new(app)
                .base_container(container)
                .route(Fixture),
            |kernel, item| kernel.middleware(item),
        )
        .into_application()
        .await
        .unwrap()
}

fn session_middleware() -> Vec<HttpMiddleware> {
    vec![
        HttpMiddleware::new(verify_csrf_http),
        HttpMiddleware::container(start_http),
    ]
}

fn container() -> Container {
    let mut container = Container::new();
    container.bind(
        SessionManager::builder(
            SessionConfig::new("array").driver("array", SessionDriverConfig::Memory),
        )
        .build(&Container::new())
        .unwrap(),
    );
    container
}

async fn send(
    application: &HttpApplication,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    csrf: Option<&str>,
) -> (StatusCode, Option<String>, String) {
    let mut request = http::Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    if let Some(csrf) = csrf {
        request = request.header(CSRF_HEADER, csrf);
    }
    let (parts, ()) = request.body(()).unwrap().into_parts();
    let response = application.handle(Request::new(parts, Body::new())).await;
    let set_cookie = response.headers().get(header::SET_COOKIE).map(|value| {
        value
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    });
    (
        response.parts.status,
        set_cookie,
        String::from_utf8(response.body.to_vec()).unwrap(),
    )
}

#[tokio::test]
async fn sessions_persist_across_requests_and_require_csrf() {
    let router = application(container(), session_middleware()).await;
    // No session cookie: nothing to protect and nothing stored.
    let (status, cookie, _) = send(&router, "POST", "/plain", None, None).await;
    assert_eq!((status, cookie), (StatusCode::OK, None));
    let (status, _, _) = send(&router, "POST", "/strict", None, None).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "strict routes protect guests"
    );

    let (status, cookie, token) = send(&router, "GET", "/token", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let cookie = cookie.unwrap();
    let (status, _, _) = send(&router, "POST", "/strict", Some(&cookie), Some(&token)).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send(&router, "POST", "/visit", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = send(&router, "POST", "/visit", Some(&cookie), Some("wrong")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, _, visits) = send(&router, "POST", "/visit", Some(&cookie), Some(&token)).await;
    assert_eq!(visits, "1");
    let (_, _, visits) = send(&router, "POST", "/visit", Some(&cookie), Some(&token)).await;
    assert_eq!(visits, "2");
}

async fn send_form(
    application: &HttpApplication,
    uri: &str,
    cookie: &str,
    body: String,
    header_token: Option<&str>,
) -> StatusCode {
    let mut request = http::Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(token) = header_token {
        request = request.header(CSRF_HEADER, token);
    }
    let (parts, ()) = request.body(()).unwrap().into_parts();
    application
        .handle(Request::new(parts, Body::from(body)))
        .await
        .parts
        .status
}

#[tokio::test]
async fn html_forms_send_the_token_as_a_field() {
    let router = application(container(), session_middleware()).await;
    let (_, cookie, token) = send(&router, "GET", "/token", None, None).await;
    let cookie = cookie.unwrap();
    for uri in ["/plain", "/strict"] {
        let ok = send_form(&router, uri, &cookie, format!("a=1&_token={token}"), None).await;
        assert_eq!(ok, StatusCode::OK, "{uri}");
        let wrong = send_form(&router, uri, &cookie, "_token=wrong".into(), None).await;
        assert_eq!(wrong, StatusCode::FORBIDDEN, "{uri}");
        let missing = send_form(&router, uri, &cookie, "a=1".into(), None).await;
        assert_eq!(missing, StatusCode::FORBIDDEN, "{uri}");
    }
    // The header wins over the field.
    let status = send_form(
        &router,
        "/plain",
        &cookie,
        format!("_token={token}"),
        Some("wrong"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // A field is ignored when the body is not a urlencoded form.
    let (parts, ()) = http::Request::builder()
        .method("POST")
        .uri("/plain")
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "text/plain")
        .body(())
        .unwrap()
        .into_parts();
    let response = router
        .handle(Request::new(parts, Body::from(format!("_token={token}"))))
        .await;
    assert_eq!(response.parts.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn missing_manager_or_middleware_is_a_server_error() {
    let router = application(Container::new(), session_middleware()).await;
    let (status, _, _) = send(&router, "GET", "/", None, None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);

    let router = application(Container::new(), Vec::new()).await;
    let (status, _, _) = send(&router, "GET", "/", None, None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}
