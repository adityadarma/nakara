// Compiled as a child module to retain access to crate-private details.
use nakara_core::Configuration;

use super::*;

#[test]
fn local_default_and_named_disks_validate() {
    let config = StorageConfig::new("local")
        .disk("local", LocalDiskConfig::new())
        .disk("archive", LocalDiskConfig::new().root("storage/archive"));
    assert!(config.validate().is_ok());
    assert_eq!(config.default_name().unwrap(), "local");
    assert_eq!(
        LocalDiskConfig::new().root_path().unwrap(),
        PathBuf::from("storage/app")
    );
    assert!(StorageConfig::new("missing").validate().is_err());
    let served = LocalDiskConfig::new()
        .url("/storage")
        .visibility(Visibility::Private);
    assert_eq!(served.base_url().unwrap(), Some("/storage"));
    assert_eq!(
        served.default_visibility().unwrap(),
        Some(Visibility::Private)
    );
    for url in ["storage", "ftp://x", "https://x/?a"] {
        assert!(
            StorageDiskConfig::from(LocalDiskConfig::new().url(url))
                .validate()
                .is_err()
        );
    }
}

#[cfg(feature = "s3")]
#[test]
fn s3_settings_validate_and_debug_redacts_credentials() {
    let config = S3DiskConfig::new("bucket")
        .region("us-east-1")
        .endpoint("http://127.0.0.1:9000")
        .prefix("tenant/files")
        .access_key_id("admin")
        .secret_access_key("supersecret");
    assert!(config.validate().is_ok());
    assert_eq!(config.key_prefix().unwrap(), "tenant/files/");
    assert!(config.path_style().unwrap());
    let debug = format!("{config:?}");
    assert!(!debug.contains("admin") && !debug.contains("supersecret"));
    assert!(
        S3DiskConfig::new("bucket")
            .endpoint("ftp://host")
            .validate()
            .is_err()
    );
    for endpoint in [
        "http://user:pass@127.0.0.1:9000",
        "http://127.0.0.1:9000?x=1",
        "http://127.0.0.1:9000#frag",
        "not a url",
    ] {
        assert!(
            S3DiskConfig::new("bucket")
                .endpoint(endpoint)
                .validate()
                .is_err(),
            "{endpoint} should be rejected"
        );
    }
    assert_eq!(
        S3DiskConfig::new("bucket").part_size().unwrap(),
        S3DiskConfig::DEFAULT_PART_SIZE
    );
    assert!(
        S3DiskConfig::new("bucket")
            .multipart_part_size(1024_u64)
            .validate()
            .is_err()
    );
    assert!(
        S3DiskConfig::new("bucket")
            .url("/relative")
            .validate()
            .is_err()
    );
    assert!(
        S3DiskConfig::new("bucket")
            .url("https://cdn.test/files")
            .visibility(Visibility::Public)
            .validate()
            .is_ok()
    );
    assert!(
        S3DiskConfig::new("bucket")
            .access_key_id("only")
            .validate()
            .is_err()
    );
}

#[cfg(feature = "s3")]
#[test]
fn only_the_default_disk_settings_are_checked_with_the_config() {
    let invalid = || S3DiskConfig::new("");
    let config = StorageConfig::new("local")
        .disk("local", LocalDiskConfig::new())
        .disk("s3", invalid());
    assert!(config.validate().is_ok());
    let config = StorageConfig::new("s3").disk("s3", invalid());
    let error = config.validate().unwrap_err();
    assert!(error.starts_with("disk `s3`:"), "{error}");
    let config = StorageConfig::new("local")
        .disk("local", LocalDiskConfig::new())
        .disk("Bad Name", LocalDiskConfig::new());
    assert!(config.validate().is_err());
}
