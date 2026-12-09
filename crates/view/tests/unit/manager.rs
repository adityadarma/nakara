// Compiled as a child module to retain access to crate-private details.
use super::*;
use serde_json::json;

fn manager() -> ViewManager {
    ViewManager::builder(ViewConfig::new())
        .template("hello", "Hello {{ name }}!")
        .template("emails.welcome", "<p>{{ name }}</p>")
        .template("layout", "[{% block body %}{% endblock %}]")
        .template(
            "page",
            "{% extends 'layout.html' %}{% block body %}{{ title|upper }}{% endblock %}",
        )
        .build()
        .unwrap()
}

#[test]
fn renders_registered_templates_with_a_context() {
    let views = manager();
    assert_eq!(
        views.render("hello", json!({"name": "Nakara"})).unwrap(),
        "Hello Nakara!"
    );
    assert_eq!(
        views.render("page", json!({"title": "home"})).unwrap(),
        "[HOME]"
    );
}

#[test]
fn escapes_html_for_html_templates() {
    let output = manager()
        .render(
            "emails.welcome",
            json!({"name": "<script>alert(1)</script>"}),
        )
        .unwrap();
    assert!(!output.contains("<script>"));
    assert!(output.contains("&lt;script&gt;"));
}

#[test]
fn missing_template_has_a_not_found_kind() {
    let error = manager().render("missing", json!({})).unwrap_err();
    assert_eq!(error.kind(), ViewErrorKind::NotFound);
    assert!(!manager().exists("missing"));
    assert!(manager().exists("hello"));
}

#[test]
fn rejects_names_that_could_leave_the_template_directory() {
    let views = manager();
    for name in [
        "",
        "..",
        "../secret",
        "a/b",
        "a..b",
        ".hidden",
        "a.",
        "/etc/passwd",
        "a b",
    ] {
        let error = views.render(name, json!({})).unwrap_err();
        assert_eq!(error.kind(), ViewErrorKind::InvalidName, "{name:?}");
        assert!(!views.exists(name), "{name:?}");
    }
}

#[test]
fn render_errors_do_not_contain_context_values() {
    let views = ViewManager::builder(ViewConfig::new())
        .template("broken", "{{ secret|nofilter }}")
        .build();
    // An unknown filter fails when the template is compiled or first rendered.
    let message = match views {
        Err(error) => error.to_string(),
        Ok(views) => views
            .render("broken", json!({"secret": "hunter2"}))
            .unwrap_err()
            .to_string(),
    };
    assert!(!message.contains("hunter2"));
}

#[test]
fn loads_templates_from_the_configured_directory() {
    let directory = std::env::temp_dir().join(format!("nakara-view-{}", std::process::id()));
    std::fs::create_dir_all(directory.join("emails")).unwrap();
    std::fs::write(directory.join("emails/hi.txt"), "Hi {{ name }}").unwrap();
    let views = ViewManager::builder(
        ViewConfig::new()
            .path(directory.to_string_lossy().into_owned())
            .extension("txt"),
    )
    .build()
    .unwrap();
    assert_eq!(
        views.render("emails.hi", json!({"name": "Ana"})).unwrap(),
        "Hi Ana"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn configurators_add_filters_and_globals() {
    let views = ViewManager::builder(ViewConfig::new())
        .template("t", "{{ app }} {{ 'x'|shout }}")
        .configure(|env| {
            env.add_global("app", "Nakara");
            env.add_filter("shout", |value: String| format!("{value}!"));
        })
        .build()
        .unwrap();
    assert_eq!(views.render("t", json!({})).unwrap(), "Nakara x!");
}

#[test]
fn html_response_sets_the_content_type() {
    use nakara_http::IntoResponse;
    let response = manager()
        .html("hello", json!({"name": "A"}))
        .unwrap()
        .into_response();
    assert_eq!(
        response.parts.headers.get("content-type").unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(&response.body[..], b"Hello A!");
}
