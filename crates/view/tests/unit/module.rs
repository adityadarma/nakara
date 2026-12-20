// Compiled as a child module to retain access to crate-private details.
use super::*;
use nakara_core::{Application, Container, ExecutionMode, Lifecycle};
use serde_json::json;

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
