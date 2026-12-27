use nakara_http::HttpError;

use super::*;

#[test]
fn a_missing_object_is_a_404_and_an_existing_one_a_409() {
    let missing = HttpError::from(StorageError::not_found("read"));
    assert!(matches!(&missing, HttpError::NotFound(message) if message == "not found"));

    let existing = HttpError::from(StorageError::new(
        "write",
        StorageErrorKind::AlreadyExists,
        "object exists",
    ));
    assert!(matches!(&existing, HttpError::Conflict(message) if message == "already exists"));
}

#[test]
fn every_other_kind_is_a_server_error() {
    for error in [
        StorageError::invalid_path("../escape"),
        StorageError::unsupported("url", "not offered"),
        StorageError::backend("read"),
    ] {
        assert!(matches!(HttpError::from(error), HttpError::Internal(_)));
    }
}
