// Compiled as a child module to retain access to crate-private details.
use super::*;
use nakara_core::{Application, Container, ExecutionMode, Lifecycle};
use serde_json::json;

#[cfg(feature = "http")]
#[tokio::test]
async fn an_errors_template_replaces_the_built_in_error_page() {
    let app = Application::builder()
        .config(|| Ok::<_, String>(ViewConfig::new()))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Http,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(ViewProvider::new().configure(|env| {
            env.add_template_owned("errors/404.html", "gone {{ status }} {{ message }}")
                .unwrap();
        })) as Box<dyn Provider>],
    )
    .await
    .unwrap();
    let templates = lifecycle
        .container()
        .resolve::<nakara_http::ErrorTemplates>()
        .unwrap();
    assert_eq!(
        templates.render(nakara_http::StatusCode::NOT_FOUND, "nope"),
        Some("gone 404 nope".to_owned())
    );
    assert_eq!(
        templates.render(nakara_http::StatusCode::FORBIDDEN, "nope"),
        None
    );
}

#[tokio::test]
async fn binds_the_view_manager_in_worker_mode() {
    let app = Application::builder()
        .config(|| Ok::<_, String>(ViewConfig::new()))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(ViewProvider::new().configure(|env| {
            env.add_global("app", "Nakara");
            env.add_template_owned("hi.html", "{{ app }}").unwrap();
        })) as Box<dyn Provider>],
    )
    .await
    .unwrap();
    let views = lifecycle.container().resolve::<ViewManager>().unwrap();
    assert_eq!(views.render("hi", json!({})).unwrap(), "Nakara");
}
