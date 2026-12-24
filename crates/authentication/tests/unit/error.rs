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
