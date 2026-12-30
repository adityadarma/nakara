// Compiled as a child module to retain access to crate-private details.
use super::*;

fn fresh() -> Session {
    Session::new(State {
        id: new_id(),
        loaded: false,
        presented: false,
        expires_at: None,
        replaced: Vec::new(),
        payload: Payload::default(),
        dirty: false,
    })
}

#[test]
fn a_flash_redirect_flashes_and_answers_303() {
    use nakara_http::StatusCode;

    let session = fresh();
    let response = session.redirect_with_status("/items", "Saved").unwrap();
    assert_eq!(response.parts.status, StatusCode::SEE_OTHER);
    assert_eq!(response.parts.headers["location"], "/items");
    assert_eq!(session.get::<String>("status").as_deref(), Some("Saved"));

    let response = session.redirect_with_error("/items/new", "Taken").unwrap();
    assert_eq!(response.parts.headers["location"], "/items/new");
    assert_eq!(session.get::<String>("error").as_deref(), Some("Taken"));

    session.flash_redirect("/x", "notice", 7).unwrap();
    assert_eq!(session.get::<i64>("notice"), Some(7));
}

#[test]
fn stores_typed_values_and_marks_changes() {
    let session = fresh();
    assert!(!session.state().dirty);
    assert_eq!(session.get::<i64>("user"), None);
    session.put("user", 7).unwrap();
    session.put("cart", vec!["a", "b"]).unwrap();
    assert!(session.state().dirty);
    assert_eq!(session.get::<i64>("user"), Some(7));
    assert_eq!(session.get::<String>("user"), None, "wrong type");
    assert_eq!(session.get::<Vec<String>>("cart").unwrap(), ["a", "b"]);
    assert!(session.has("cart"));
    assert_eq!(session.pull::<i64>("user"), Some(7));
    assert!(!session.has("user"));
    assert!(session.forget("missing").is_none());
    session.clear();
    assert!(session.all().is_empty());
}

#[test]
fn flash_values_last_one_more_request() {
    let session = fresh();
    session.flash("status", "saved").unwrap();
    let mut payload = session.state().payload.clone();
    // End of this request: still there for the next one.
    assert!(payload.age_flash());
    assert_eq!(payload.data["status"], "saved");
    // End of the next request: gone.
    assert!(payload.age_flash());
    assert!(!payload.data.contains_key("status"));
    assert!(!payload.age_flash());

    let session = fresh();
    session.flash("status", "saved").unwrap();
    session.state().payload.age_flash();
    session.reflash();
    session.state().payload.age_flash();
    assert!(session.has("status"), "reflash keeps it one more request");
    session.state().payload.age_flash();
    assert!(!session.has("status"));

    let session = fresh();
    session.flash("status", "saved").unwrap();
    session.state().payload.age_flash();
    session.put("status", "kept").unwrap();
    session.state().payload.age_flash();
    assert_eq!(session.get::<String>("status").unwrap(), "kept");
}

#[test]
fn regenerate_keeps_values_and_replaces_loaded_ids() {
    let session = fresh();
    let first = session.id();
    session.put("user", 1).unwrap();
    session.regenerate();
    assert_ne!(session.id(), first);
    assert!(
        session.state().replaced.is_empty(),
        "a new session has no stored id to destroy"
    );
    session.state().loaded = true;
    let second = session.id();
    session.invalidate();
    assert_eq!(session.state().replaced, [second]);
    assert!(session.all().is_empty());
    assert!(is_id(&session.id()));
}

#[test]
fn csrf_token_is_created_once_and_verified() {
    let session = fresh();
    assert!(!session.verify_token(Some("anything")));
    let token = session.token();
    assert_eq!(session.token(), token);
    assert!(session.verify_token(Some(&token)));
    assert!(!session.verify_token(Some("wrong")));
    assert!(!session.verify_token(Some("")));
    assert!(!session.verify_token(None));
    let renewed = session.regenerate_token();
    assert_ne!(renewed, token);
    assert!(!session.verify_token(Some(&token)));
}

#[test]
fn the_csrf_token_comes_from_the_header_or_a_form_body() {
    use nakara_http::contract::{HeaderMap, HeaderValue, header};

    let mut headers = HeaderMap::new();
    headers.insert(CSRF_HEADER, HeaderValue::from_static("from-header"));
    assert_eq!(
        supplied_csrf_token(&headers, None).as_deref(),
        Some("from-header")
    );

    let mut urlencoded = HeaderMap::new();
    urlencoded.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-www-form-urlencoded"),
    );
    assert_eq!(
        supplied_csrf_token(&urlencoded, Some(b"a=1&_token=from-form")).as_deref(),
        Some("from-form")
    );

    let mut multipart = HeaderMap::new();
    multipart.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("multipart/form-data; boundary=b"),
    );
    let body: &[u8] =
        b"--b\r\nContent-Disposition: form-data; name=\"_token\"\r\n\r\nfrom-multipart\r\n--b--\r\n";
    assert_eq!(
        supplied_csrf_token(&multipart, Some(body)).as_deref(),
        Some("from-multipart")
    );
    assert_eq!(supplied_csrf_token(&multipart, Some(b"garbage")), None);

    headers.insert(
        header::CONTENT_TYPE,
        multipart[header::CONTENT_TYPE].clone(),
    );
    assert_eq!(
        supplied_csrf_token(&headers, Some(body)).as_deref(),
        Some("from-header"),
        "the header wins"
    );
}
