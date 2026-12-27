use super::*;
use nakara_http::contract::{Body, FromRequestParts, RequestParts, StatusCode, header};
use nakara_http::{HttpError, IntoResponse};
use serde::Deserialize;
#[cfg(feature = "database-rules")]
use std::sync::{Arc, Mutex};

#[derive(Deserialize, Validate)]
struct Input {
    #[validate(length(min = 2, message = "name must contain at least two characters"))]
    name: String,
}

#[derive(Validate)]
struct AvatarUpload {
    #[validate(file(
        required,
        max_size = 64,
        mime = ["image/png"],
        extensions = ["png"],
        image
    ))]
    avatar: File,
}

#[derive(Validate)]
struct GalleryUpload {
    #[validate(files(required, max_count = 2, image))]
    gallery: Vec<File>,
}

#[derive(Validate)]
struct CustomFileMessage {
    #[validate(file(required, image, message = "avatar must be a real image"))]
    avatar: File,
}

#[derive(Validate)]
struct ConditionalInput {
    status: String,
    attachment: Option<String>,
    #[validate(required_if(
        "status",
        "published",
        message = "published articles need a description"
    ))]
    description: Option<String>,
    #[validate(required_with("attachment", message = "add a caption with every attachment"))]
    attachment_caption: Option<String>,
    #[validate(sometimes, email)]
    contact_email: Option<String>,
}

#[derive(Validate)]
struct MultipartTextAndFiles {
    title: String,
    tags: Vec<String>,
    #[validate(file(required, image))]
    avatar: File,
}

#[cfg(feature = "database-rules")]
#[derive(Deserialize, Validate)]
struct UpdateUserInput {
    #[validate(unique(table = "users", column = "email", ignore = "user_id:i64"))]
    email: String,
}

#[cfg(feature = "database-rules")]
#[derive(Deserialize, Validate)]
struct DatabaseRulesInput {
    #[validate(unique(table = "users", column = "email", message = "email is taken"))]
    email: String,
    #[validate(exists(table = "roles", column = "id", message = "role is invalid"))]
    role_id: i64,
}

#[cfg(feature = "database-rules")]
#[derive(Deserialize, Validate)]
struct UniqueOnlyInput {
    #[validate(unique(table = "users", column = "email"))]
    email: String,
}

#[cfg(feature = "database-rules")]
struct FakeOrm {
    found: bool,
}

#[cfg(feature = "database-rules")]
type RecordedIgnore = Option<(String, ValidationValue)>;

#[cfg(feature = "database-rules")]
struct RecordingOrm {
    ignores: Arc<Mutex<Vec<RecordedIgnore>>>,
}

#[cfg(feature = "database-rules")]
#[async_trait::async_trait]
impl ValidationDatabase for RecordingOrm {
    async fn exists(
        &self,
        _: &str,
        _: &str,
        _: &ValidationValue,
        ignore: Option<(&str, &ValidationValue)>,
    ) -> Result<bool, ValidationDatabaseError> {
        self.ignores
            .lock()
            .unwrap()
            .push(ignore.map(|(column, value)| (column.into(), value.clone())));
        Ok(false)
    }
}

#[cfg(feature = "database-rules")]
#[async_trait::async_trait]
impl ValidationDatabase for FakeOrm {
    async fn exists(
        &self,
        _: &str,
        _: &str,
        _: &ValidationValue,
        _: Option<(&str, &ValidationValue)>,
    ) -> Result<bool, ValidationDatabaseError> {
        Ok(self.found)
    }
}

/// Request parts as the dispatcher hands them to extractors: the buffered
/// body is stored in the request extensions.
fn parts(content_type: &str, body: impl Into<Vec<u8>>) -> RequestParts {
    let (mut parts, ()) = http::Request::builder()
        .header(header::CONTENT_TYPE, content_type)
        .body(())
        .unwrap()
        .into_parts();
    parts.extensions.insert(Body::from(body.into()));
    parts
}

/// Runs extractor `T` and turns a rejection into its response status and JSON body.
async fn extract<T>(
    mut parts: RequestParts,
    state: &Container,
) -> Result<T, (StatusCode, serde_json::Value)>
where
    T: FromRequestParts<Container, Rejection = HttpError>,
{
    match T::from_request_parts(&mut parts, state).await {
        Ok(value) => Ok(value),
        Err(error) => {
            let response = error.into_response();
            let body =
                serde_json::from_slice(&response.body).expect("rejection body should be JSON");
            Err((response.parts.status, body))
        }
    }
}

fn request(body: &str) -> RequestParts {
    parts("application/json", body)
}

fn multipart_body(boundary: &str, body: Vec<u8>) -> RequestParts {
    parts(&format!("multipart/form-data; boundary={boundary}"), body)
}

fn multipart_request(file_name: &str, content_type: &str, bytes: &[u8]) -> RequestParts {
    let boundary = "nakara-boundary";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    multipart_body(boundary, body)
}

fn multipart_text_and_file_request() -> RequestParts {
    let boundary = "oikos-mixed";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nNakara\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"tags\"\r\n\r\nrust\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"tags\"\r\n\r\nweb\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"avatar.png\"\r\nContent-Type: image/png\r\n\r\n"
    );
    let mut bytes = body.into_bytes();
    bytes.extend_from_slice(b"\x89PNG\r\n\x1a\nimage");
    bytes.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    multipart_body(boundary, bytes)
}

#[tokio::test]
async fn accepts_valid_json_and_rejects_invalid_fields() {
    let state = Container::new();
    let input = extract::<ValidJson<Input>>(request(r#"{"name":"Ada"}"#), &state)
        .await
        .unwrap_or_else(|_| panic!("valid input should be accepted"));
    assert_eq!(input.name, "Ada");

    let error = extract::<ValidJson<Input>>(request(r#"{"name":"A"}"#), &state)
        .await
        .err()
        .expect("short name should be rejected");
    assert_eq!(error.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error.1["message"], "validation failed");
    assert_eq!(
        error.1["errors"]["name"],
        serde_json::json!(["name must contain at least two characters"])
    );
}

#[tokio::test]
async fn falls_back_to_the_rule_name_without_a_custom_message() {
    #[derive(Deserialize, Validate)]
    struct DefaultMessage {
        #[validate(email)]
        email: String,
    }

    let state = Container::new();
    let error =
        extract::<ValidJson<DefaultMessage>>(request(r#"{"email":"not-an-email"}"#), &state)
            .await
            .err()
            .expect("invalid email should be rejected");
    assert_eq!(error.1["errors"]["email"], serde_json::json!(["email"]));
}

#[tokio::test]
async fn rejects_invalid_json() {
    let state = Container::new();
    let error = extract::<ValidJson<Input>>(request("{"), &state)
        .await
        .err()
        .expect("malformed JSON should be rejected");
    assert_eq!(error.0, StatusCode::BAD_REQUEST);
    assert!(
        error.1["error"]["message"]
            .as_str()
            .is_some_and(|message| message.starts_with("invalid JSON"))
    );
}

#[tokio::test]
async fn rejection_body_is_not_wrapped_in_error() {
    let state = Container::new();
    let (_, body) = extract::<ValidJson<Input>>(request(r#"{"name":"A"}"#), &state)
        .await
        .err()
        .expect("short name should be rejected");
    assert_eq!(body["message"], "validation failed");
    assert_eq!(
        body["errors"]["name"],
        serde_json::json!(["name must contain at least two characters"])
    );
    assert!(body.get("error").is_none());
}

#[tokio::test]
async fn accepts_validated_binary_uploads_and_rejects_renamed_files() {
    let state = Container::new();
    let png = b"\x89PNG\r\n\x1a\nminimal";
    let upload = extract::<ValidMultipart<AvatarUpload>>(
        multipart_request("avatar.png", "image/png", png),
        &state,
    )
    .await
    .unwrap_or_else(|_| panic!("valid PNG upload should be accepted"));
    assert_eq!(upload.avatar.bytes, png);

    let rejection = extract::<ValidMultipart<AvatarUpload>>(
        multipart_request("avatar.png", "image/png", b"not an image"),
        &state,
    )
    .await
    .err()
    .expect("renamed binary should be rejected");
    assert_eq!(
        rejection.1["errors"]["avatar"],
        serde_json::json!(["must contain a PNG, JPEG, GIF, or WebP image"])
    );
}

#[tokio::test]
async fn file_rules_use_a_custom_message_for_every_file_failure() {
    let state = Container::new();
    let rejection = extract::<ValidMultipart<CustomFileMessage>>(
        multipart_request("avatar.png", "image/png", b"not an image"),
        &state,
    )
    .await
    .err()
    .expect("renamed binary should fail");
    assert_eq!(
        rejection.1["errors"]["avatar"],
        serde_json::json!(["avatar must be a real image"])
    );
}

#[tokio::test]
async fn validates_multiple_files() {
    let state = Container::new();
    let boundary = "nakara-gallery";
    let mut body = Vec::new();
    for name in ["one.png", "two.png", "three.png"] {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"gallery\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
        body.extend_from_slice(b"\x89PNG\r\n\x1a\nimage");
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let request = multipart_body(boundary, body);
    let rejection = extract::<ValidMultipart<GalleryUpload>>(request, &state)
        .await
        .err()
        .expect("three files should exceed max_count");
    assert_eq!(
        rejection.1["errors"]["gallery"],
        serde_json::json!(["must not contain more than 2 files"])
    );
}

#[tokio::test]
async fn maps_multipart_text_scalars_repeated_arrays_and_files_together() {
    let state = Container::new();
    let result =
        extract::<ValidMultipart<MultipartTextAndFiles>>(multipart_text_and_file_request(), &state)
            .await;
    let ValidMultipart(input) = match result {
        Ok(input) => input,
        Err(_) => panic!("mixed multipart input should map"),
    };
    assert_eq!(input.title, "Nakara");
    assert_eq!(input.tags, vec!["rust", "web"]);
    assert_eq!(input.avatar.file_name.as_deref(), Some("avatar.png"));
}

#[test]
fn conditional_rules_require_values_only_when_their_conditions_match() {
    let invalid = ConditionalInput {
        status: "published".into(),
        attachment: Some("manual.pdf".into()),
        description: None,
        attachment_caption: None,
        contact_email: None,
    };
    let errors =
        validator::Validate::validate(&invalid).expect_err("conditions should require fields");
    assert!(errors.errors().contains_key("description"));
    assert!(errors.errors().contains_key("attachment_caption"));
    assert_eq!(
        errors.field_errors()["description"][0].message.as_deref(),
        Some("published articles need a description")
    );
    assert_eq!(
        errors.field_errors()["attachment_caption"][0]
            .message
            .as_deref(),
        Some("add a caption with every attachment")
    );

    let valid = ConditionalInput {
        status: "draft".into(),
        attachment: None,
        description: None,
        attachment_caption: None,
        contact_email: None,
    };
    validator::Validate::validate(&valid).expect("unmatched conditions should allow absent values");
}

#[test]
fn sometimes_skips_optional_field_but_validates_when_present() {
    let invalid = ConditionalInput {
        status: "draft".into(),
        attachment: None,
        description: None,
        attachment_caption: None,
        contact_email: Some("not-an-email".into()),
    };
    let errors =
        validator::Validate::validate(&invalid).expect_err("present email should be checked");
    assert!(errors.errors().contains_key("contact_email"));
}

#[cfg(feature = "database-rules")]
#[test]
fn database_rule_can_take_its_unique_ignore_value_from_a_typed_route_parameter() {
    let input = UpdateUserInput {
        email: "ada@example.com".into(),
    };
    let rules = input.database_rules();
    let ignore = rules[0]
        .ignore
        .expect("derive should retain ignore metadata");
    assert_eq!(ignore.parameter, "user_id");
    assert_eq!(ignore.column, "id");
    assert!(matches!(ignore.value_kind, RouteValueKind::I64));
}

#[cfg(feature = "database-rules")]
#[tokio::test]
async fn database_rules_run_with_an_external_orm_adapter() {
    let unique = DatabaseRulesInput {
        email: "ada@example.com".into(),
        role_id: 1,
    };
    let error = unique
        .validate_database()
        .check_with(&FakeOrm { found: true })
        .await
        .unwrap_err();
    assert_eq!(
        error,
        DatabaseValidationError::Invalid {
            field: "email".into(),
            messages: vec!["email is taken".into()]
        }
    );

    let exists = DatabaseRulesInput {
        email: "new@example.com".into(),
        role_id: 1,
    };
    let error = exists
        .validate_database()
        .check_with(&FakeOrm { found: false })
        .await
        .unwrap_err();
    assert_eq!(
        error,
        DatabaseValidationError::Invalid {
            field: "role_id".into(),
            messages: vec!["role is invalid".into()]
        }
    );
}

#[cfg(feature = "database-rules")]
#[tokio::test]
async fn json_extractor_resolves_database_adapter_automatically() {
    let ignores = Arc::new(Mutex::new(Vec::new()));
    let mut state = Container::new();
    state.bind(ValidationDatabaseService(Arc::new(RecordingOrm {
        ignores: ignores.clone(),
    })));
    let request = request(r#"{"email":"new@example.com"}"#);
    let result = extract::<ValidJson<UniqueOnlyInput>>(request, &state).await;
    assert!(result.is_ok());
    assert_eq!(*ignores.lock().unwrap(), vec![None]);
}

#[test]
fn messages_lists_sorted_field_lines_with_a_code_fallback() {
    #[derive(Validate)]
    struct Signup {
        #[validate(length(min = 2, message = "is too short"))]
        name: String,
        #[validate(email)]
        email: String,
    }
    let errors = ValidatorValidate::validate(&Signup {
        name: "a".into(),
        email: "nope".into(),
    })
    .unwrap_err();
    assert_eq!(messages(&errors), ["email: email", "name: is too short"]);
}
