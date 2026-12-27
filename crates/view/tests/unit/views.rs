use nakara_core::{Application, ExecutionMode, Lifecycle};
use nakara_http::{IntoResponse, StatusCode};
use serde_json::json;

use super::*;
use crate::{ViewConfig, ViewProvider};

fn parts(name: Option<&str>) -> RequestParts {
    let mut request = nakara_http::http::Request::builder().uri("/");
    if let Some(name) = name {
        request = request.header("x-name", name);
    }
    request.body(()).unwrap().into_parts().0
}

fn shared_name<'a>(parts: &'a mut RequestParts, _: &'a Container) -> ComposerFuture<'a> {
    Box::pin(async move {
        let name = parts
            .headers
            .get("x-name")
            .and_then(|name| name.to_str().ok());
        Ok(json!({ "name": name, "site": "Nakara" }))
    })
}

async fn container(provider: ViewProvider) -> Container {
    let app = Application::builder()
        .config(|| Ok::<_, String>(ViewConfig::new()))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(provider.configure(|env| {
            env.add_template_owned("hi.html", "{{ site }}:{{ name }}:{{ page }}")
                .unwrap();
        })) as Box<dyn nakara_core::Provider>],
    )
    .await
    .unwrap();
    lifecycle.container().clone()
}

async fn views(provider: ViewProvider, parts: &mut RequestParts) -> Result<Views, HttpError> {
    let container = container(provider).await;
    Views::from_request_parts(parts, &container).await
}

fn body(response: &Response) -> String {
    String::from_utf8(response.body.to_vec()).unwrap()
}

#[tokio::test]
async fn shared_data_reaches_the_page_and_the_request_is_visible_to_the_composer() {
    let provider = ViewProvider::new().share(shared_name);
    let views = views(provider, &mut parts(Some("Ana"))).await.unwrap();
    let response = views.response("hi", json!({ "page": "home" })).unwrap();
    assert_eq!(response.parts.status, StatusCode::OK);
    assert_eq!(body(&response), "Nakara:Ana:home");
}

#[tokio::test]
async fn handler_data_wins_over_shared_data_and_unit_means_no_data() {
    let provider = ViewProvider::new().share(shared_name);
    let views = views(provider, &mut parts(Some("Ana"))).await.unwrap();
    let response = views
        .response("hi", json!({ "site": "Blog", "page": "x" }))
        .unwrap();
    assert_eq!(body(&response), "Blog:Ana:x");
    assert_eq!(body(&views.response("hi", ()).unwrap()), "Nakara:Ana:");
}

#[tokio::test]
async fn later_composers_override_earlier_ones() {
    let provider = ViewProvider::new()
        .share(shared_name)
        .share(|_, _| Box::pin(async { Ok(json!({ "site": "Second" })) }));
    let views = views(provider, &mut parts(None)).await.unwrap();
    assert_eq!(body(&views.response("hi", ()).unwrap()), "Second:None:");
}

#[tokio::test]
async fn a_status_can_wrap_the_response() {
    let views = views(ViewProvider::new(), &mut parts(None)).await.unwrap();
    let page = views.response("hi", json!({ "page": "form" })).unwrap();
    let response = (StatusCode::UNPROCESSABLE_ENTITY, page).into_response();
    assert_eq!(response.parts.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body(&response), "::form");
}

#[tokio::test]
async fn data_that_is_not_an_object_is_a_server_error() {
    let views = views(ViewProvider::new(), &mut parts(None)).await.unwrap();
    assert!(matches!(
        views.html("hi", json!([1, 2])),
        Err(HttpError::Internal(_))
    ));

    let provider = ViewProvider::new().share(|_, _| Box::pin(async { Ok(json!("text")) }));
    assert!(matches!(
        views_error(provider).await,
        HttpError::Internal(_)
    ));
}

async fn views_error(provider: ViewProvider) -> HttpError {
    match views(provider, &mut parts(None)).await {
        Err(error) => error,
        Ok(_) => panic!("a composer that returns text must fail"),
    }
}

#[tokio::test]
async fn a_failing_composer_fails_the_extraction() {
    let provider = ViewProvider::new()
        .share(|_, _| Box::pin(async { Err(HttpError::Forbidden("no".into())) }));
    assert!(matches!(
        views_error(provider).await,
        HttpError::Forbidden(_)
    ));
}

#[tokio::test]
async fn without_a_view_provider_extraction_fails() {
    let result = Views::from_request_parts(&mut parts(None), &Container::new()).await;
    assert!(matches!(result, Err(HttpError::Internal(_))));
}
