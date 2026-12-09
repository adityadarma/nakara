// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::ViewConfig;
use nakara_core::{Container, TaskScopes};
use serde_json::json;

fn manager(source: &str) -> Arc<ViewManager> {
    Arc::new(
        ViewManager::builder(ViewConfig::new())
            .template("hi", source)
            .build()
            .unwrap(),
    )
}

#[tokio::test]
async fn static_calls_use_the_scoped_manager() {
    let mut container = Container::new();
    container.bind(TaskScopes::new().with(ViewScope::new(manager("Hi {{ name }}"))));
    let (rendered, free, exists, missing) = container
        .scoped(async {
            (
                View::render("hi", json!({"name": "Ana"})),
                render("hi", json!({"name": "Bo"})),
                View::exists("hi"),
                View::render("nope", json!({})),
            )
        })
        .await;
    assert_eq!(rendered.unwrap(), "Hi Ana");
    assert_eq!(free.unwrap(), "Hi Bo");
    assert!(exists);
    assert_eq!(missing.unwrap_err().kind(), ViewErrorKind::NotFound);
}

#[tokio::test]
async fn scopes_keep_applications_apart() {
    let (mut a, mut b) = (Container::new(), Container::new());
    a.bind(TaskScopes::new().with(ViewScope::new(manager("A"))));
    b.bind(TaskScopes::new().with(ViewScope::new(manager("B"))));
    let (x, y) = tokio::join!(
        a.scoped(async { View::render("hi", json!({})).unwrap() }),
        b.scoped(async { View::render("hi", json!({})).unwrap() }),
    );
    assert_eq!((x.as_str(), y.as_str()), ("A", "B"));
}

#[tokio::test]
async fn html_uses_the_scoped_manager() {
    use nakara_http::IntoResponse;
    let mut container = Container::new();
    container.bind(TaskScopes::new().with(ViewScope::new(manager("<b>{{ n }}</b>"))));
    let response = container
        .scoped(async { View::html("hi", json!({"n": 1})).unwrap().into_response() })
        .await;
    assert_eq!(&response.body[..], b"<b>1</b>");
}
