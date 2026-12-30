use super::*;
use nakara_http::IntoResponse;
use nakara_http::contract::{Body, FromRequestParts, RequestParts, StatusCode, header};
use serde::Deserialize;
#[cfg(feature = "database-rules")]
use std::sync::{Arc, Mutex};

#[derive(Deserialize)]
struct Optional {
    #[serde(default, deserialize_with = "blank_is_none")]
    note: Option<String>,
}

#[test]
fn blank_is_none_reads_a_blank_field_as_missing() {
    for (body, expected) in [
        (serde_json::json!({ "note": "" }), None),
        (serde_json::json!({ "note": "  " }), None),
        (serde_json::json!({ "note": null }), None),
        (serde_json::json!({}), None),
        (serde_json::json!({ "note": " hello " }), Some("hello")),
    ] {
        let parsed: Optional = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(parsed.note.as_deref(), expected, "{body}");
    }
}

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
    T: FromRequestParts<Container>,
    T::Rejection: IntoResponse,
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

#[derive(Deserialize, Validate)]
struct FormInput {
    #[validate(length(min = 2, message = "must have at least 2 characters"))]
    name: String,
}

fn form(body: &str, headers: &[(&str, &str)]) -> RequestParts {
    let mut builder =
        http::Request::builder().header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let (mut parts, ()) = builder.body(()).unwrap().into_parts();
    parts
        .extensions
        .insert(Body::from(body.as_bytes().to_vec()));
    parts
}

async fn submit(mut parts: RequestParts) -> Result<FormInput, Box<HttpResponse>> {
    <ValidForm<FormInput> as FromRequestParts<Container>>::from_request_parts(
        &mut parts,
        &Container::new(),
    )
    .await
    .map(|form| form.0)
    .map_err(Box::new)
}

#[tokio::test]
async fn a_valid_form_reaches_the_handler() {
    let input = submit(form("name=Ada", &[])).await.unwrap();
    assert_eq!(input.name, "Ada");
}

#[tokio::test]
async fn a_form_without_a_session_is_a_422() {
    let response = submit(form(
        "name=A",
        &[
            ("referer", "http://localhost/register"),
            ("host", "localhost"),
        ],
    ))
    .await
    .err()
    .unwrap();
    assert_eq!(response.parts.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(body["errors"]["name"][0], "must have at least 2 characters");
}

#[tokio::test]
async fn a_form_with_the_wrong_content_type_is_a_415() {
    let mut parts = parts("application/json", "name=Ada");
    parts
        .headers
        .insert(header::REFERER, "/register".parse().unwrap());
    let response = submit(parts).await.err().unwrap();
    assert_eq!(response.parts.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[cfg(feature = "session")]
mod back {
    use super::*;

    const BROWSER: &str = "text/html,application/xhtml+xml,*/*;q=0.8";
    use nakara_session::{Session, SessionConfig, SessionDriverConfig, SessionManager};

    async fn session() -> Session {
        SessionManager::builder(
            SessionConfig::new("memory")
                .driver("memory", SessionDriverConfig::Memory)
                .secure(false),
        )
        .build(&Container::new())
        .unwrap()
        .load(None)
        .await
        .unwrap()
    }

    async fn refused(body: &str, headers: &[(&str, &str)]) -> (HttpResponse, Session) {
        let session = session().await;
        let mut parts = form(body, headers);
        parts.extensions.insert(session.clone());
        (*submit(parts).await.err().unwrap(), session)
    }

    #[tokio::test]
    async fn a_refused_form_redirects_back_and_flashes_the_errors() {
        let (response, session) = refused(
            "name=A",
            &[
                ("referer", "http://localhost:3000/register?plan=pro"),
                ("host", "localhost:3000"),
                ("accept", BROWSER),
            ],
        )
        .await;
        assert_eq!(response.parts.status, StatusCode::SEE_OTHER);
        assert_eq!(
            response.parts.headers[header::LOCATION],
            "/register?plan=pro"
        );
        assert_eq!(
            session.get::<serde_json::Value>("errors").unwrap(),
            serde_json::json!({ "name": ["must have at least 2 characters"] })
        );
        assert_eq!(
            session.get::<String>("error").unwrap(),
            "name: must have at least 2 characters"
        );
    }

    #[tokio::test]
    async fn a_relative_referer_is_followed() {
        let (response, _) =
            refused("name=A", &[("referer", "/register"), ("accept", BROWSER)]).await;
        assert_eq!(response.parts.status, StatusCode::SEE_OTHER);
        assert_eq!(response.parts.headers[header::LOCATION], "/register");
    }

    #[tokio::test]
    async fn a_referer_on_another_host_is_a_422() {
        let (response, session) = refused(
            "name=A",
            &[
                ("referer", "https://evil.example/register"),
                ("host", "localhost"),
            ],
        )
        .await;
        assert_eq!(response.parts.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(session.get::<String>("error").is_none());
    }

    #[tokio::test]
    async fn a_referer_that_would_leave_the_site_is_a_422() {
        for referer in ["//evil.example/x", "http://localhost//evil.example/x"] {
            let (response, _) = refused(
                "name=A",
                &[
                    ("referer", referer),
                    ("host", "localhost"),
                    ("accept", BROWSER),
                ],
            )
            .await;
            assert_eq!(
                response.parts.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{referer}"
            );
        }
    }

    #[tokio::test]
    async fn a_missing_referer_is_a_422() {
        let (response, _) = refused("name=A", &[]).await;
        assert_eq!(response.parts.status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn a_valid_form_flashes_nothing() {
        let session = session().await;
        let mut parts = form("name=Ada", &[("referer", "/register"), ("accept", BROWSER)]);
        parts.extensions.insert(session.clone());
        assert!(submit(parts).await.is_ok());
        assert!(session.get::<String>("error").is_none());
    }
}

#[cfg(feature = "session")]
mod negotiation {
    use super::*;
    use nakara_session::{Session, SessionConfig, SessionDriverConfig, SessionManager};

    const BROWSER: &str = "text/html,application/xhtml+xml,*/*;q=0.8";

    async fn session() -> Session {
        SessionManager::builder(
            SessionConfig::new("memory")
                .driver("memory", SessionDriverConfig::Memory)
                .secure(false),
        )
        .build(&Container::new())
        .unwrap()
        .load(None)
        .await
        .unwrap()
    }

    fn with(mut parts: RequestParts, session: &Session, accept: Option<&str>) -> RequestParts {
        parts
            .headers
            .insert(header::REFERER, "/upload".parse().unwrap());
        if let Some(accept) = accept {
            parts
                .headers
                .insert(header::ACCEPT, accept.parse().unwrap());
        }
        parts.extensions.insert(session.clone());
        parts
    }

    async fn upload(parts: RequestParts) -> HttpResponse {
        extract_response::<ValidMultipart<AvatarUpload>>(parts).await
    }

    async fn extract_response<T>(mut parts: RequestParts) -> HttpResponse
    where
        T: FromRequestParts<Container>,
        T::Rejection: IntoResponse,
    {
        match T::from_request_parts(&mut parts, &Container::new()).await {
            Ok(_) => panic!("the input should be refused"),
            Err(error) => error.into_response(),
        }
    }

    #[tokio::test]
    async fn a_browser_upload_that_fails_redirects_back_with_the_errors() {
        let session = session().await;
        let parts = with(
            multipart_request("avatar.txt", "text/plain", b"not an image"),
            &session,
            Some(BROWSER),
        );
        let response = upload(parts).await;
        assert_eq!(response.parts.status, StatusCode::SEE_OTHER);
        assert_eq!(response.parts.headers[header::LOCATION], "/upload");
        assert!(session.get::<serde_json::Value>("errors").is_some());
    }

    #[tokio::test]
    async fn an_upload_that_asks_for_json_gets_the_422() {
        for accept in [Some("application/json"), Some("*/*"), None] {
            let session = session().await;
            let parts = with(
                multipart_request("avatar.txt", "text/plain", b"not an image"),
                &session,
                accept,
            );
            let response = upload(parts).await;
            assert_eq!(
                response.parts.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{accept:?}"
            );
            assert!(session.get::<serde_json::Value>("errors").is_none());
        }
    }

    #[tokio::test]
    async fn an_accept_that_names_html_and_json_prefers_json() {
        let session = session().await;
        let parts = with(
            form("name=A", &[]),
            &session,
            Some("text/html, application/json"),
        );
        let response = extract_response::<ValidForm<FormInput>>(parts).await;
        assert_eq!(response.parts.status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn a_fetch_form_without_html_in_accept_gets_the_422() {
        let session = session().await;
        let parts = with(form("name=A", &[]), &session, Some("*/*"));
        let response = extract_response::<ValidForm<FormInput>>(parts).await;
        assert_eq!(response.parts.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}
