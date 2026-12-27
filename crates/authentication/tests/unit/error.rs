// Tests are compiled as a child module so they retain crate-private access.
use super::*;

#[test]
fn internal_error_display_and_debug_redact_credentials() {
    let error = AuthError::Internal(
        "Authorization: Bearer bearer-token postgres://admin:supersecret@db/app".into(),
    );
    for visible in [error.to_string(), format!("{error:?}")] {
        assert!(!visible.contains("bearer-token"), "{visible}");
        assert!(!visible.contains("supersecret"), "{visible}");
        assert!(visible.contains(nakara_core::telemetry::REDACTED));
    }
}

#[test]
fn forbidden_carries_its_message_into_a_403() {
    let error = AuthError::Forbidden {
        message: "not your post".into(),
    };
    assert_eq!(error.code(), "E_AUTHORIZATION_FAILURE");
    assert!(matches!(
        HttpError::from(error),
        HttpError::Forbidden(message) if message == "not your post"
    ));
}

#[test]
fn an_auth_error_keeps_its_headers_when_it_becomes_an_http_error() {
    use nakara_http::contract::{StatusCode, header};

    let challenge = AuthError::Unauthorized {
        guard: "api".into(),
        challenge: Some("Bearer realm=\"app\"".into()),
    };
    let response = HttpError::from(challenge).into_response();
    assert_eq!(response.parts.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        response.parts.headers[header::WWW_AUTHENTICATE],
        "Bearer realm=\"app\""
    );

    let throttled = AuthError::TooManyAttempts { retry_after: 42 };
    let response = HttpError::from(throttled).into_response();
    assert_eq!(response.parts.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.parts.headers[header::RETRY_AFTER], "42");

    let plain = AuthError::InvalidCredentials;
    let response = HttpError::from(plain).into_response();
    assert!(
        !response
            .parts
            .headers
            .contains_key(header::WWW_AUTHENTICATE)
    );
    assert!(!response.parts.headers.contains_key(header::RETRY_AFTER));
}
