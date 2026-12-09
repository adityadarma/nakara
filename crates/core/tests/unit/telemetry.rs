// Compiled as a child module to retain access to crate-private details.
use super::*;

fn absent(value: &str) {
    for secret in [
        "supersecret",
        "bearer-token",
        "basic-blob",
        "api-secret",
        "query-secret",
        "path-secret",
        "cookie-secret",
    ] {
        assert!(!value.contains(secret), "{secret} leaked in {value}");
    }
}

#[tokio::test]
async fn correlation_ids_validate_serialize_and_scope() {
    let id: CorrelationId = "req_ABC-123.4".parse().unwrap();
    assert_eq!(id.to_string(), "req_ABC-123.4");
    assert_eq!(serde_json::to_string(&id).unwrap(), r#""req_ABC-123.4""#);
    assert_eq!(
        serde_json::from_str::<CorrelationId>(r#""req_ABC-123.4""#).unwrap(),
        id
    );
    for invalid in ["", "has space", "line\nbreak", "a/b", &"x".repeat(129)] {
        assert!(invalid.parse::<CorrelationId>().is_err(), "{invalid:?}");
    }
    assert!(CorrelationId::current().is_none());
    let found = id
        .clone()
        .scope(async { CorrelationId::current().unwrap() })
        .await;
    assert_eq!(found, id);
    assert!(CorrelationId::current().is_none());
}

#[test]
fn redacts_headers_urls_credentials_json_and_sql_parameters() {
    assert_eq!(
        redact_header("Authorization", "Bearer bearer-token"),
        REDACTED
    );
    assert_eq!(redact_header("X-Api-Key", "api-secret"), REDACTED);
    assert_eq!(redact_field("db_password_hint", "supersecret"), REDACTED);
    assert_eq!(redact_field("custom_token_value", "bearer-token"), REDACTED);
    assert_eq!(redact_header("X-Request-ID", "safe-id"), "safe-id");

    let url = redact_url(
        "postgres://admin:supersecret@db/app/reset/path-secret?token=query-secret&mode=safe#cookie-secret",
    );
    absent(&url);
    assert!(url.contains("mode=safe"), "{url}");
    let target = redact_url("/users/1?access_token=query-secret&view=full");
    absent(&target);
    assert!(target.contains("view=full"), "{target}");
    assert_eq!(redact_url("not a url supersecret"), REDACTED_URL);

    let text = redact_text(
        "password=supersecret Authorization: Bearer bearer-token api_key=api-secret url=https://u:supersecret@host/path?token=query-secret",
    );
    absent(&text);
    assert!(text.contains(REDACTED));

    let json = serde_json::json!({
        "email": "person@example.test",
        "password": "supersecret",
        "nested": {"access_token": "bearer-token", "url": "https://u:supersecret@host/"},
        "items": [{"cookie": "cookie-secret"}],
    });
    let safe = serde_json::to_string(&redact_json(&json)).unwrap();
    absent(&safe);
    assert!(safe.contains("person@example.test"));
    assert_eq!(redact_sql_parameters(3), "[3 SQL parameters redacted]");
}

#[test]
fn free_text_is_single_line_and_bounded() {
    let safe = redact_text(&format!("hello\nworld {}", "x".repeat(2_000)));
    assert!(!safe.contains('\n'));
    assert!(safe.chars().count() <= MAX_SAFE_TEXT_CHARS + 1);
}

#[test]
fn plain_path_fast_path_matches_the_url_parser() {
    for target in [
        "/",
        "/ping",
        "/ping/",
        "/api/users/42",
        "/api/users/42/",
        "/api/token/abc123",
        "/reset/",
        "/reset/abc/def",
        "/users/reset/abc123/profile",
        "/password",
        "/a/signed/xyz/b",
        "/files/report-v1.2_final~x.pdf",
        "/Verify/Me",
        "/api/v1/invite/xyz",
        "/api/access_token/xyz",
        "/api/api-key/xyz",
        "/api/session-id/xyz",
        "/a//b",
        "//host/path",
        "/./a",
        "/a/../b",
        "/a/.",
        "/a%2Fb",
        "/a?x=1",
        "/a#frag",
        "/a b",
        "/\u{e9}t\u{e9}",
        "/a\\b",
    ] {
        assert_eq!(redact_url(target), redact_parsed_url(target), "{target}");
    }
    assert!(redact_plain_path("/ping").is_some());
    assert!(redact_plain_path("/a?x=1").is_none());
    assert!(redact_plain_path("//host").is_none());
}

#[test]
fn generated_ids_are_unique_valid_uuid_v4_strings() {
    let ids: std::collections::HashSet<String> = (0..10_000)
        .map(|_| CorrelationId::new().as_str().to_owned())
        .collect();
    assert_eq!(ids.len(), 10_000);
    for id in ids.iter().take(100) {
        let uuid = uuid::Uuid::parse_str(id).expect("generated ID is a UUID");
        assert_eq!(uuid.get_version_num(), 4);
        assert_eq!(uuid.get_variant(), uuid::Variant::RFC4122);
        assert_eq!(uuid.hyphenated().to_string(), *id);
        assert!(id.parse::<CorrelationId>().is_ok());
    }
}

#[test]
fn ids_generated_on_different_threads_do_not_collide() {
    let handles: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                (0..2_000)
                    .map(|_| CorrelationId::new().as_str().to_owned())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let all: std::collections::HashSet<String> = handles
        .into_iter()
        .flat_map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(all.len(), 16_000);
}
