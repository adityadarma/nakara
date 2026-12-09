// Compiled as a child module to retain access to crate-private details.
use serde::Deserialize;

use super::*;
use crate::contract::{Request, RequestParts};

#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}

fn parts(content_type: Option<&str>, body: &'static str) -> RequestParts {
    let mut builder = ::http::Request::builder().uri("/login");
    if let Some(content_type) = content_type {
        builder = builder.header("content-type", content_type);
    }
    let (mut parts, ()) = builder.body(()).unwrap().into_parts();
    parts.extensions.insert(Body::from_static(body.as_bytes()));
    let _ = Request::new(parts.clone(), Body::new());
    parts
}

async fn extract(content_type: Option<&str>, body: &'static str) -> Result<Login, HttpError> {
    let mut parts = parts(content_type, body);
    <Form<Login> as contract::FromRequestParts<Container>>::from_request_parts(
        &mut parts,
        &Container::new(),
    )
    .await
    .map(|Form(login)| login)
}

#[tokio::test]
async fn decodes_a_urlencoded_body_with_percent_escapes() {
    let login = extract(
        Some("application/x-www-form-urlencoded; charset=UTF-8"),
        "email=ana%40example.com&password=a+b%26c",
    )
    .await
    .unwrap();
    assert_eq!(login.email, "ana@example.com");
    assert_eq!(login.password, "a b&c");
}

#[tokio::test]
async fn rejects_other_content_types_with_415() {
    for content_type in [None, Some("application/json"), Some("text/plain")] {
        let error = extract(content_type, "email=a&password=b")
            .await
            .err()
            .unwrap();
        assert!(
            matches!(error, HttpError::UnsupportedMediaType(_)),
            "{content_type:?}"
        );
    }
}

#[tokio::test]
async fn rejects_missing_fields_with_400_and_no_values_in_the_message() {
    let error = extract(
        Some("application/x-www-form-urlencoded"),
        "email=secret-value",
    )
    .await
    .err()
    .unwrap();
    match error {
        HttpError::BadRequest(message) => assert!(!message.contains("secret-value")),
        other => panic!("expected 400, got {other:?}"),
    }
}

#[test]
fn form_field_reads_the_first_matching_key() {
    assert_eq!(
        form_field(b"a=1&_token=x%20y&_token=z", "_token").as_deref(),
        Some("x y")
    );
    assert_eq!(form_field(b"a=1", "_token"), None);
    assert_eq!(form_field(b"%zz", "_token"), None);
}
