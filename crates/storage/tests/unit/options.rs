// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn options_reject_header_injection_and_bad_metadata() {
    assert!(
        WriteOptions::new()
            .content_type("text/plain")
            .cache_control("max-age=60")
            .content_disposition("attachment; filename=\"a.txt\"")
            .metadata("owner-id", "42")
            .validate("write")
            .is_ok()
    );
    for options in [
        WriteOptions::new().content_type("text/plain\r\nx-amz-acl: public-read"),
        WriteOptions::new().cache_control(""),
        WriteOptions::new().content_disposition("é"),
        WriteOptions::new().metadata("Owner", "x"),
        WriteOptions::new().metadata("owner_id", "x"),
        WriteOptions::new().metadata("owner", "line\nbreak"),
        WriteOptions::new().metadata("big", "x".repeat(2048)),
    ] {
        let error = options.validate("write").unwrap_err();
        assert_eq!(
            error.kind(),
            StorageErrorKind::InvalidOptions,
            "{options:?}"
        );
    }
    assert!(
        TemporaryUrlOptions::new()
            .response_content_disposition("inline\n")
            .validate("temporary_url")
            .is_err()
    );
}

#[test]
fn expiry_bounds_and_visibility_parsing() {
    assert!(expiry("temporary_url", Duration::from_secs(1)).is_ok());
    assert!(expiry("temporary_url", MAX_TEMPORARY_URL_LIFETIME).is_ok());
    assert!(expiry("temporary_url", Duration::from_millis(500)).is_err());
    assert!(
        expiry(
            "temporary_url",
            MAX_TEMPORARY_URL_LIFETIME + Duration::from_secs(1)
        )
        .is_err()
    );
    assert_eq!("public".parse::<Visibility>().unwrap(), Visibility::Public);
    assert!("PUBLIC".parse::<Visibility>().is_err());
    assert_eq!(
        guess_content_type("a/b.PDF").as_deref(),
        Some("application/pdf")
    );
    assert_eq!(guess_content_type("a/noext"), None);
    let upload = TemporaryUploadUrl {
        url: "https://example.test/?X-Amz-Signature=secret".into(),
        method: "PUT".into(),
        headers: Vec::new(),
    };
    assert!(!format!("{upload:?}").contains("secret"));
}
