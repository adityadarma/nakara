// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn display_and_debug_redact_credentials() {
    let error = SessionError::new(
        "cookie=cookie-secret redis://default:supersecret@cache/0?token=query-secret",
    );
    for visible in [error.to_string(), format!("{error:?}")] {
        for secret in ["cookie-secret", "supersecret", "query-secret"] {
            assert!(!visible.contains(secret), "{visible}");
        }
    }
}
