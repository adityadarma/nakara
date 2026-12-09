// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn accepts_object_paths_and_rejects_traversal() {
    assert_eq!(
        object_path("reports/2027/a.pdf").unwrap(),
        "reports/2027/a.pdf"
    );
    assert_eq!(prefix("").unwrap(), "");
    assert_eq!(prefix("reports/").unwrap(), "reports");
    for invalid in [
        "",
        "/absolute",
        "../secret",
        "a/../b",
        "a/./b",
        "a//b",
        "a\\b",
        "a\nb",
    ] {
        assert!(object_path(invalid).is_err(), "{invalid:?}");
    }
    assert!(object_path(&"x".repeat(MAX_PATH_BYTES + 1)).is_err());
}

#[test]
fn directory_helpers() {
    assert_eq!(child("", "a/b"), Some("a/b"));
    assert_eq!(child("a", "a/b/c"), Some("b/c"));
    assert_eq!(child("a", "ab/c"), None);
    assert_eq!(child("a", "a"), None);
    assert_eq!(
        ancestors_under("a", ["a/b/c/d.txt", "a/e.txt", "x/y.txt"].into_iter()),
        ["a/b", "a/b/c"]
    );
    assert_eq!(ancestors_under("", ["a/b.txt"].into_iter()), ["a"]);
    assert!(directory("delete_directory", "").is_err());
    assert!(directory("delete_directory", "/").is_err());
    assert_eq!(directory("delete_directory", "a/").unwrap(), "a");
}

#[test]
fn urls_are_encoded_and_bases_validated() {
    assert_eq!(
        join_url("https://cdn.test/files/", "a b/ü+(1).txt"),
        "https://cdn.test/files/a%20b/%C3%BC%2B%281%29.txt"
    );
    assert!(validate_base_url("https://cdn.test", false).is_ok());
    assert!(validate_base_url("http://127.0.0.1:9000/base", false).is_ok());
    assert!(validate_base_url("/storage", true).is_ok());
    for invalid in [
        "/storage",
        "//evil.test",
        "ftp://host",
        "https://",
        "https://user:pass@host",
        "https://host/?a=1",
        "https://host/#x",
        "https://host/a b",
        "",
    ] {
        assert!(validate_base_url(invalid, false).is_err(), "{invalid:?}");
    }
    assert!(validate_base_url("//evil.test", true).is_err());
}
