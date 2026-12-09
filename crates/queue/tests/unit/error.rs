// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn safe_surface_never_formats_the_internal_source() {
    let secret = "postgres://admin:supersecret@db/app";
    let error = JobError::new("REPORT FAILED!", "Could not render\nreport\t42")
        .with_source(anyhow::anyhow!("connection failed: {secret}"));
    assert_eq!(error.code(), "report_failed");
    assert_eq!(error.message(), "Could not render report 42");
    assert_eq!(
        error.to_string(),
        "report_failed: Could not render report 42"
    );
    assert!(!format!("{error:?}").contains("supersecret"));
    assert!(!error.persisted().contains("supersecret"));
    assert!(error.source().unwrap().to_string().contains("supersecret"));
}

#[test]
fn sanitizes_control_characters_and_bounds_length() {
    let message = format!("line1\r\nline2\0 {}", "x".repeat(1000));
    let error = JobError::new("", message);
    assert_eq!(error.code(), "job_failed");
    assert!(!error.message().chars().any(char::is_control));
    assert!(error.message().chars().count() <= MAX_JOB_ERROR_MESSAGE);
    assert!(!error.message().contains("  "));
}

#[test]
fn persisted_message_redacts_known_secret_shapes() {
    let error = JobError::new(
        "upstream_failed",
        "Authorization: Bearer bearer-token password=supersecret https://u:secret@host/?token=query-secret",
    );
    let visible = error.persisted();
    for secret in ["bearer-token", "supersecret", "query-secret"] {
        assert!(!visible.contains(secret), "{visible}");
    }
    assert!(visible.contains(nakara_core::telemetry::REDACTED));
}

#[test]
fn anyhow_conversion_uses_a_generic_safe_message() {
    let error: JobError = anyhow::anyhow!("token=supersecret").into();
    assert_eq!(error.persisted(), "job_failed: job failed");
    assert!(!error.to_string().contains("supersecret"));
}
