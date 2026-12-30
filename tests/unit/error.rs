// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::http::IntoResponse;

fn status(error: AppError) -> u16 {
    HttpError::from(error).into_response().parts.status.as_u16()
}

#[test]
fn each_error_has_its_status() {
    assert_eq!(status(AppError::not_found("badge not found")), 404);
    assert_eq!(status(AppError::forbidden("not yours")), 403);
    assert_eq!(status(AppError::conflict("taken")), 409);
    assert_eq!(status(AppError::internal("secret detail")), 500);
}

#[test]
fn the_public_message_reaches_the_client() {
    let response =
        HttpError::from(AppError::conflict("That badge is already used.")).into_response();
    let body = String::from_utf8_lossy(&response.body).to_string();
    assert!(body.contains("That badge is already used."), "{body}");
}

#[test]
fn an_internal_error_does_not_reach_the_client() {
    let response = HttpError::from(AppError::internal("db password is hunter2")).into_response();
    let body = String::from_utf8_lossy(&response.body).to_string();
    assert!(!body.contains("hunter2"), "{body}");
}

#[test]
fn an_internal_error_is_redacted_when_it_is_printed() {
    let error = AppError::internal("postgres://admin:supersecret@db/app");
    assert!(!format!("{error}").contains("supersecret"));
    assert!(!format!("{error:?}").contains("supersecret"));
}

#[cfg(feature = "database-http")]
#[test]
fn a_database_error_keeps_the_framework_mapping() {
    use crate::database::DatabaseError;

    assert_eq!(
        status(DatabaseError::NotFound("outlets".into()).into()),
        404
    );
    assert_eq!(status(DatabaseError::Configuration("x".into()).into()), 500);
}

#[cfg(feature = "database-http")]
#[test]
fn only_a_missing_record_becomes_not_found() {
    use crate::database::DatabaseError;

    let missing = AppError::not_found_or(DatabaseError::NotFound("x".into()), "gone");
    assert!(matches!(&missing, AppError::NotFound(message) if message == "gone"));
    assert_eq!(status(missing), 404);

    let broken = AppError::not_found_or(DatabaseError::Configuration("x".into()), "gone");
    assert!(matches!(broken, AppError::Database(_)));
    assert_eq!(status(broken), 500);
}

#[cfg(feature = "authentication")]
#[test]
fn an_auth_error_keeps_the_framework_mapping() {
    use crate::authentication::AuthError;

    assert_eq!(status(AuthError::InvalidCredentials.into()), 401);
    assert_eq!(status(AuthError::CsrfMismatch.into()), 403);
}
