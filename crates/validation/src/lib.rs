extern crate self as nakara_validation;

#[cfg(feature = "database-rules")]
use std::collections::HashMap;
#[cfg(feature = "http")]
use std::ops::Deref;

#[cfg(feature = "http")]
use nakara_core::Container;
#[cfg(feature = "multipart")]
use nakara_http::multipart_data;
#[cfg(feature = "http")]
use nakara_http::{
    HttpError, IntoResponse,
    contract::{Body, FromRequestParts as ContractFromRequestParts, HttpResponse, RequestParts},
};
#[cfg(feature = "multipart")]
pub use nakara_http::{MultipartData, UploadedFile};
pub use nakara_validation_macros::Validate;
#[cfg(feature = "http")]
use serde::de::DeserializeOwned;
#[cfg(feature = "http")]
use serde_json::{Value, json};
#[cfg(feature = "http")]
use validator::{ValidationErrors, ValidationErrorsKind};

pub use validator::{self, Validate as ValidatorValidate};

mod module;
#[cfg(feature = "scaffold")]
mod scaffold;

pub use module::ValidationProvider;

/// Reads an empty or blank string as `None`, for a form field that may be
/// left empty. A browser sends every field of a form, so an empty box arrives
/// as `""`. Other values are trimmed.
///
/// ```ignore
/// #[derive(Deserialize, Validate)]
/// struct Update {
///     #[serde(default, deserialize_with = "blank_is_none")]
///     password: Option<String>,
/// }
/// ```
#[cfg(feature = "http")]
pub fn blank_is_none<'de, D>(deserializer: D) -> std::result::Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;

    Ok(Option::<String>::deserialize(deserializer)?
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty()))
}

/// One `field: message` line per failed rule of a `validator` check, sorted.
/// A rule without a custom message falls back to its code.
pub fn messages(errors: &validator::ValidationErrors) -> Vec<String> {
    let mut lines = Vec::new();
    for (field, items) in errors.field_errors() {
        for item in items {
            let message = item.message.as_deref().unwrap_or(item.code.as_ref());
            lines.push(format!("{field}: {message}"));
        }
    }
    lines.sort();
    lines
}

/// Parses and validates JSON with a consistent rejection shape.
#[cfg(feature = "http")]
pub struct ValidJson<T>(pub T);

/// Parses and validates an HTML form (`application/x-www-form-urlencoded`).
///
/// When a rule fails, the handler does not run. With the `session` feature,
/// the errors are flashed under `errors` (field to messages) and `error` (one
/// line) and the response redirects back to the page named by `Referer`.
/// That needs a browser: `Accept` must ask for `text/html` and not name JSON.
/// Without a session, for `fetch` or `curl`, or when `Referer` is missing or
/// points to another host, the response is the 422 JSON of `ValidJson`.
#[cfg(feature = "http")]
pub struct ValidForm<T>(pub T);

/// Multipart input parsed by `nakara-http` and validated by this crate.
///
/// Implement [`MultipartForm`] for a request type to map its text and file
/// fields. Its normal `validator::Validate` implementation is then applied.
/// A refused upload answers like [`ValidForm`]: a redirect back with the errors
/// flashed for a browser page, the 422 JSON for everything else.
#[cfg(feature = "multipart")]
pub struct ValidMultipart<T>(pub T);

/// Framework name for an uploaded binary field.
#[cfg(feature = "multipart")]
pub type File = UploadedFile;

/// Determines whether a value satisfies a conditional `required` rule.
/// Application DTO fields normally use `Option<T>`, `String`, or `Vec<T>`.
pub trait Present {
    fn is_present(&self) -> bool;
}

impl<T> Present for Option<T> {
    fn is_present(&self) -> bool {
        self.is_some()
    }
}
impl Present for String {
    fn is_present(&self) -> bool {
        !self.trim().is_empty()
    }
}
impl Present for &str {
    fn is_present(&self) -> bool {
        !self.trim().is_empty()
    }
}
impl<T> Present for Vec<T> {
    fn is_present(&self) -> bool {
        !self.is_empty()
    }
}
impl Present for bool {
    fn is_present(&self) -> bool {
        *self
    }
}
macro_rules! scalar_present {
    ($($type:ty),* $(,)?) => { $(
        impl Present for $type { fn is_present(&self) -> bool { true } }
    )* };
}
scalar_present!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);

pub fn is_present(value: &impl Present) -> bool {
    value.is_present()
}

pub fn matches_value(value: impl std::fmt::Display, expected: &str) -> bool {
    value.to_string() == expected
}

#[cfg(feature = "database-rules")]
#[derive(Clone, Copy)]
pub enum DatabaseRuleKind {
    Unique,
    Exists,
}

#[cfg(feature = "database-rules")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationValue {
    String(String),
    I64(i64),
    U32(u32),
    Uuid(uuid::Uuid),
    Ulid(ulid::Ulid),
}

#[cfg(feature = "database-rules")]
impl From<String> for ValidationValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}
#[cfg(feature = "database-rules")]
impl From<&str> for ValidationValue {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}
#[cfg(feature = "database-rules")]
impl From<i64> for ValidationValue {
    fn from(value: i64) -> Self {
        Self::I64(value)
    }
}
#[cfg(feature = "database-rules")]
impl From<u32> for ValidationValue {
    fn from(value: u32) -> Self {
        Self::U32(value)
    }
}
#[cfg(feature = "database-rules")]
impl From<uuid::Uuid> for ValidationValue {
    fn from(value: uuid::Uuid) -> Self {
        Self::Uuid(value)
    }
}
#[cfg(feature = "database-rules")]
impl From<ulid::Ulid> for ValidationValue {
    fn from(value: ulid::Ulid) -> Self {
        Self::Ulid(value)
    }
}

#[cfg(feature = "database-rules")]
#[async_trait::async_trait]
pub trait ValidationDatabase: Send + Sync {
    async fn exists(
        &self,
        table: &str,
        column: &str,
        value: &ValidationValue,
        ignore: Option<(&str, &ValidationValue)>,
    ) -> Result<bool, ValidationDatabaseError>;
}

#[cfg(feature = "database-rules")]
#[derive(Clone)]
pub struct ValidationDatabaseService(pub std::sync::Arc<dyn ValidationDatabase>);

#[cfg(feature = "database-rules")]
#[derive(Debug)]
pub struct ValidationDatabaseError;

/// Database-rule failures usable in HTTP handlers, CLI commands, workers, and jobs.
#[cfg(feature = "database-rules")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseValidationError {
    Adapter,
    RouteParameter,
    Invalid {
        field: String,
        messages: Vec<String>,
    },
}

#[cfg(feature = "database-rules")]
pub struct DatabaseRule {
    pub field: &'static str,
    pub table: &'static str,
    pub column: &'static str,
    pub value: ValidationValue,
    pub kind: DatabaseRuleKind,
    pub message: Option<&'static str>,
    pub ignore: Option<DatabaseIgnore>,
}

#[cfg(feature = "database-rules")]
#[derive(Clone, Copy)]
pub struct DatabaseIgnore {
    pub parameter: &'static str,
    pub column: &'static str,
    pub value_kind: RouteValueKind,
}

#[cfg(feature = "database-rules")]
#[derive(Clone, Copy)]
pub enum RouteValueKind {
    String,
    I64,
    U32,
    Uuid,
    Ulid,
}

pub trait DatabaseValidate: Sync {
    #[cfg(feature = "database-rules")]
    fn database_rules(&self) -> Vec<DatabaseRule> {
        Vec::new()
    }

    #[cfg(feature = "database-rules")]
    fn validate_database(&self) -> DatabaseValidation<'_>
    where
        Self: Sized,
    {
        DatabaseValidation {
            input: self,
            ignore: None,
            route_params: HashMap::new(),
        }
    }
}

#[cfg(feature = "database-rules")]
pub struct DatabaseValidation<'a> {
    input: &'a dyn DatabaseValidate,
    ignore: Option<(&'static str, ValidationValue)>,
    route_params: HashMap<String, String>,
}

#[cfg(feature = "database-rules")]
impl<'a> DatabaseValidation<'a> {
    pub fn ignore<T: Into<ValidationValue>>(mut self, column: &'static str, value: T) -> Self {
        self.ignore = Some((column, value.into()));
        self
    }

    pub fn route_params(mut self, params: HashMap<String, String>) -> Self {
        self.route_params = params;
        self
    }

    pub async fn check_with(
        self,
        database: &dyn ValidationDatabase,
    ) -> Result<(), DatabaseValidationError> {
        let mut errors = Vec::new();
        for rule in self.input.database_rules() {
            let ignore = if matches!(rule.kind, DatabaseRuleKind::Unique) {
                if let Some(ignore) = self.ignore.clone() {
                    Some(ignore)
                } else {
                    rule.ignore
                        .map(|ignore| {
                            self.route_params
                                .get(ignore.parameter)
                                .ok_or(())
                                .and_then(|value| parse_route_value(value, ignore.value_kind))
                                .map(|value| (ignore.column, value))
                        })
                        .transpose()
                        .map_err(|_| DatabaseValidationError::RouteParameter)?
                }
            } else {
                None
            };
            let found = database
                .exists(
                    rule.table,
                    rule.column,
                    &rule.value,
                    ignore.as_ref().map(|(column, value)| (*column, value)),
                )
                .await
                .map_err(|_| DatabaseValidationError::Adapter)?;
            let invalid = match rule.kind {
                DatabaseRuleKind::Unique => found,
                DatabaseRuleKind::Exists => !found,
            };
            if invalid {
                let message = rule
                    .message
                    .map(str::to_owned)
                    .unwrap_or_else(|| match rule.kind {
                        DatabaseRuleKind::Unique => {
                            format!("{} has already been taken", rule.field)
                        }
                        DatabaseRuleKind::Exists => format!("{} does not exist", rule.field),
                    });
                errors.push((rule.field.to_owned(), message));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            let (field, message) = errors.remove(0);
            Err(DatabaseValidationError::Invalid {
                field,
                messages: vec![message],
            })
        }
    }
}

#[cfg(feature = "database-rules")]
fn parse_route_value(value: &str, kind: RouteValueKind) -> Result<ValidationValue, ()> {
    match kind {
        RouteValueKind::String => Ok(value.into()),
        RouteValueKind::I64 => value.parse::<i64>().map(Into::into).map_err(|_| ()),
        RouteValueKind::U32 => value.parse::<u32>().map(Into::into).map_err(|_| ()),
        RouteValueKind::Uuid => value.parse::<uuid::Uuid>().map(Into::into).map_err(|_| ()),
        RouteValueKind::Ulid => value.parse::<ulid::Ulid>().map(Into::into).map_err(|_| ()),
    }
}

#[cfg(feature = "http")]
impl<T> Deref for ValidJson<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(feature = "http")]
impl<T> Deref for ValidForm<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(feature = "multipart")]
impl<T> Deref for ValidMultipart<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Maps parsed multipart fields to an application input type.
#[cfg(feature = "multipart")]
pub trait MultipartForm: Sized {
    fn from_multipart(data: &MultipartData) -> Result<Self, MultipartFormError>;
}

/// Deserializes a multipart text field. Repeated values become a JSON array;
/// a single value that is valid JSON (such as `["rust","web"]`) is decoded
/// as JSON, otherwise it is treated as a string.
#[cfg(feature = "multipart")]
pub fn multipart_value<T: DeserializeOwned>(
    data: &MultipartData,
    field: &str,
) -> Result<T, MultipartFormError> {
    let values = data.texts(field);
    let value = match values {
        [] => Value::Null,
        [value] => serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.clone())),
        values => Value::Array(values.iter().cloned().map(Value::String).collect()),
    };
    serde_json::from_value(value)
        .map_err(|_| MultipartFormError::field(field, "has an invalid value"))
}

#[cfg(feature = "multipart")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultipartFormError {
    field: String,
    message: String,
}

#[cfg(feature = "multipart")]
impl MultipartFormError {
    pub fn field(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

/// Validation rules for one binary upload. MIME and extension checks are
/// useful allow-lists, while [`FileRules::image`] verifies actual image magic
/// bytes to prevent a renamed binary from being accepted as an image.
#[cfg(feature = "multipart")]
#[derive(Clone, Debug, Default)]
pub struct FileRules {
    required: bool,
    max_size: Option<usize>,
    mime_types: Vec<String>,
    extensions: Vec<String>,
    image: bool,
    message: Option<String>,
}

#[cfg(feature = "multipart")]
impl FileRules {
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub fn max_size(mut self, bytes: usize) -> Self {
        self.max_size = Some(bytes);
        self
    }
    pub fn mime_types(mut self, values: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.mime_types = values.into_iter().map(Into::into).collect();
        self
    }
    pub fn extensions(mut self, values: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.extensions = values.into_iter().map(Into::into).collect();
        self
    }
    pub fn image(mut self) -> Self {
        self.image = true;
        self
    }
    pub fn message(mut self, value: impl Into<String>) -> Self {
        self.message = Some(value.into());
        self
    }

    fn error(&self, field: &str, default: impl Into<String>) -> MultipartFormError {
        MultipartFormError::field(
            field,
            self.message.clone().unwrap_or_else(|| default.into()),
        )
    }

    pub fn validate(
        &self,
        field: &str,
        file: Option<&UploadedFile>,
    ) -> Result<(), MultipartFormError> {
        let Some(file) = file else {
            return if self.required {
                Err(self.error(field, "is required"))
            } else {
                Ok(())
            };
        };
        if let Some(max_size) = self.max_size
            && file.len() > max_size
        {
            return Err(self.error(field, format!("must not exceed {max_size} bytes")));
        }
        if !self.mime_types.is_empty()
            && !file
                .content_type
                .as_deref()
                .is_some_and(|mime| self.mime_types.iter().any(|allowed| allowed == mime))
        {
            return Err(self.error(field, "has an unsupported content type"));
        }
        if !self.extensions.is_empty()
            && !file.extension().is_some_and(|extension| {
                self.extensions
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(extension))
            })
        {
            return Err(self.error(field, "has an unsupported file extension"));
        }
        if self.image && !is_image(&file.bytes) {
            return Err(self.error(field, "must contain a PNG, JPEG, GIF, or WebP image"));
        }
        Ok(())
    }

    pub fn validate_all(
        &self,
        field: &str,
        files: &[UploadedFile],
        max_count: Option<usize>,
    ) -> Result<(), MultipartFormError> {
        if self.required && files.is_empty() {
            return Err(self.error(field, "is required"));
        }
        if let Some(max_count) = max_count
            && files.len() > max_count
        {
            return Err(self.error(
                field,
                format!("must not contain more than {max_count} files"),
            ));
        }
        for file in files {
            self.validate(field, Some(file))?;
        }
        Ok(())
    }
}

#[cfg(feature = "multipart")]
fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

/// Parses the buffered JSON body and validates it.
#[cfg(all(feature = "http", not(feature = "database-rules")))]
impl<T: DeserializeOwned + validator::Validate + Send> ContractFromRequestParts<Container>
    for ValidJson<T>
{
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        _: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            nakara_http::require_json_content_type(&parts.headers)?;
            let body = parts
                .extensions
                .get::<Body>()
                .ok_or_else(|| HttpError::BadRequest("request body is missing".into()))?;
            let value: T = serde_json::from_slice(body)
                .map_err(|error| HttpError::BadRequest(format!("invalid JSON: {error}")))?;
            value
                .validate()
                .map_err(|errors| HttpError::Validation(fields(&errors)))?;
            Ok(Self(value))
        })
    }
}

#[cfg(all(feature = "http", feature = "database-rules"))]
impl<T: DeserializeOwned + validator::Validate + DatabaseValidate + Send>
    ContractFromRequestParts<Container> for ValidJson<T>
{
    type Rejection = HttpError;
    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        state: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let params = parts
                .extensions
                .get::<nakara_http::RouteParams>()
                .map(nakara_http::RouteParams::to_map)
                .unwrap_or_default();
            nakara_http::require_json_content_type(&parts.headers)?;
            let body = parts
                .extensions
                .get::<Body>()
                .ok_or_else(|| HttpError::BadRequest("request body is missing".into()))?;
            let value: T = serde_json::from_slice(body)
                .map_err(|error| HttpError::BadRequest(format!("invalid JSON: {error}")))?;
            value
                .validate()
                .map_err(|errors| HttpError::Validation(fields(&errors)))?;
            if !value.database_rules().is_empty() {
                value
                    .validate_database()
                    .route_params(params)
                    .check_with(
                        &*state
                            .get::<ValidationDatabaseService>()
                            .ok_or_else(|| HttpError::Internal("validation unavailable".into()))?
                            .0,
                    )
                    .await
                    .map_err(|error| match error {
                        DatabaseValidationError::Invalid { field, messages } => {
                            HttpError::Validation(serde_json::json!({field: messages}))
                        }
                        _ => HttpError::Internal("validation unavailable".into()),
                    })?;
            }
            Ok(Self(value))
        })
    }
}

#[cfg(feature = "multipart")]
impl<T: MultipartForm + validator::Validate + Send> ContractFromRequestParts<Container>
    for ValidMultipart<T>
{
    type Rejection = HttpResponse;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        _: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let value = read_multipart::<T>(parts).map_err(|error| reject_form(parts, error))?;
            Ok(Self(value))
        })
    }
}

#[cfg(feature = "multipart")]
fn read_multipart<T: MultipartForm + validator::Validate>(
    parts: &RequestParts,
) -> Result<T, FormError> {
    let body = parts.extensions.get::<Body>().ok_or_else(|| {
        FormError::Request(HttpError::BadRequest("request body is missing".into()))
    })?;
    let data = multipart_data(&parts.headers, body)
        .map_err(|error| FormError::Request(HttpError::BadRequest(error.message().into())))?;
    let value = T::from_multipart(&data)
        .map_err(|error| FormError::Invalid(json!({ error.field: [error.message] })))?;
    value
        .validate()
        .map_err(|errors| FormError::Invalid(fields(&errors)))?;
    Ok(value)
}

/// Why a form was refused: the request itself is wrong, or a rule failed.
#[cfg(feature = "http")]
enum FormError {
    Request(HttpError),
    /// Field to messages, the shape of the 422 body.
    Invalid(Value),
}

#[cfg(feature = "http")]
async fn read_form<T>(parts: &mut RequestParts, state: &Container) -> Result<T, FormError>
where
    T: DeserializeOwned + validator::Validate + Send + 'static,
{
    let nakara_http::Form(value) =
        <nakara_http::Form<T> as ContractFromRequestParts<Container>>::from_request_parts(
            parts, state,
        )
        .await
        .map_err(FormError::Request)?;
    value
        .validate()
        .map_err(|errors| FormError::Invalid(fields(&errors)))?;
    Ok(value)
}

#[cfg(all(feature = "http", feature = "database-rules"))]
async fn check_form_database<T: DatabaseValidate>(
    value: &T,
    parts: &RequestParts,
    state: &Container,
) -> Result<(), FormError> {
    if value.database_rules().is_empty() {
        return Ok(());
    }
    let params = parts
        .extensions
        .get::<nakara_http::RouteParams>()
        .map(nakara_http::RouteParams::to_map)
        .unwrap_or_default();
    let service = state
        .get::<ValidationDatabaseService>()
        .ok_or_else(|| FormError::Request(HttpError::Internal("validation unavailable".into())))?;
    value
        .validate_database()
        .route_params(params)
        .check_with(&*service.0)
        .await
        .map_err(|error| match error {
            DatabaseValidationError::Invalid { field, messages } => {
                FormError::Invalid(json!({ field: messages }))
            }
            _ => FormError::Request(HttpError::Internal("validation unavailable".into())),
        })
}

/// The response for a refused form or upload: a redirect back with flashed
/// errors when the client is a browser page and that is possible, otherwise
/// the plain error response.
#[cfg(feature = "http")]
fn reject_form(parts: &RequestParts, error: FormError) -> HttpResponse {
    match error {
        FormError::Request(error) => error.into_response(),
        FormError::Invalid(fields) => match back(parts, &fields) {
            Some(response) => response,
            None => HttpError::Validation(fields).into_response(),
        },
    }
}

#[cfg(all(feature = "http", feature = "session"))]
fn back(parts: &RequestParts, fields: &Value) -> Option<HttpResponse> {
    if !wants_html(&parts.headers) {
        return None;
    }
    let session = parts.extensions.get::<nakara_session::Session>()?;
    let location = referer_path(&parts.headers)?;
    session.flash("errors", fields).ok()?;
    session.flash("error", summary(fields)).ok()?;
    Some(nakara_http::redirect(&location))
}

#[cfg(all(feature = "http", not(feature = "session")))]
fn back(_: &RequestParts, _: &Value) -> Option<HttpResponse> {
    None
}

/// True when `Accept` asks for `text/html` and does not name JSON, as a
/// browser does when it submits a form. `fetch` and `curl` send `*/*` or JSON,
/// so they get the 422 JSON.
#[cfg(all(feature = "http", feature = "session"))]
fn wants_html(headers: &nakara_http::contract::HeaderMap) -> bool {
    let accept = headers
        .get(nakara_http::contract::header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    accept.contains("text/html") && !accept.contains("json")
}

/// The path and query of `Referer`, only when it names this host. A location
/// that could leave the site (`//host`, `/\host`) is refused.
#[cfg(all(feature = "http", feature = "session"))]
fn referer_path(headers: &nakara_http::contract::HeaderMap) -> Option<String> {
    use nakara_http::contract::{Uri, header};

    let referer: Uri = headers.get(header::REFERER)?.to_str().ok()?.parse().ok()?;
    if let Some(authority) = referer.authority() {
        let host = headers.get(header::HOST)?.to_str().ok()?;
        if !authority.as_str().eq_ignore_ascii_case(host) {
            return None;
        }
    }
    let path = referer.path_and_query()?.as_str();
    (path.starts_with('/') && !path.starts_with("//") && !path.starts_with("/\\"))
        .then(|| path.to_owned())
}

/// `field: message` lines of a 422 body, joined for a single alert.
#[cfg(all(feature = "http", feature = "session"))]
fn summary(fields: &Value) -> String {
    let mut lines = Vec::new();
    if let Value::Object(map) = fields {
        for (field, value) in map {
            if let Value::Array(items) = value {
                lines.extend(
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|message| format!("{field}: {message}")),
                );
            }
        }
    }
    lines.sort();
    lines.join("; ")
}

/// Parses the urlencoded body and validates it.
#[cfg(all(feature = "http", not(feature = "database-rules")))]
impl<T: DeserializeOwned + validator::Validate + Send + 'static> ContractFromRequestParts<Container>
    for ValidForm<T>
{
    type Rejection = HttpResponse;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        state: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let value = read_form::<T>(parts, state)
                .await
                .map_err(|error| reject_form(parts, error))?;
            Ok(Self(value))
        })
    }
}

/// Like the plain impl, then runs the `unique` and `exists` rules.
#[cfg(all(feature = "http", feature = "database-rules"))]
impl<T: DeserializeOwned + validator::Validate + DatabaseValidate + Send + 'static>
    ContractFromRequestParts<Container> for ValidForm<T>
{
    type Rejection = HttpResponse;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        state: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let value = read_form::<T>(parts, state)
                .await
                .map_err(|error| reject_form(parts, error))?;
            check_form_database(&value, parts, state)
                .await
                .map_err(|error| reject_form(parts, error))?;
            Ok(Self(value))
        })
    }
}

#[cfg(feature = "http")]
fn fields(errors: &ValidationErrors) -> Value {
    let mut result = serde_json::Map::new();
    for (field, kind) in errors.errors() {
        let value = match kind {
            ValidationErrorsKind::Field(items) => json!(
                items
                    .iter()
                    // `validator` stores `message = "..."` from a field rule in
                    // `ValidationError::message`. Keep the rule code as the
                    // backwards-compatible fallback when the application has not
                    // supplied a public message.
                    .map(|error| error.message.as_deref().unwrap_or(error.code.as_ref()))
                    .collect::<Vec<_>>()
            ),
            ValidationErrorsKind::Struct(nested) => fields(nested),
            ValidationErrorsKind::List(list) => json!(
                list.iter()
                    .map(|(index, nested)| (index.to_string(), fields(nested)))
                    .collect::<serde_json::Map<_, _>>()
            ),
        };
        result.insert(field.to_string(), value);
    }
    Value::Object(result)
}

pub mod prelude {
    #[cfg(feature = "database-rules")]
    pub use crate::{
        DatabaseRule, DatabaseRuleKind, DatabaseValidate, ValidationDatabase,
        ValidationDatabaseError, ValidationDatabaseService, ValidationValue,
    };
    #[cfg(feature = "multipart")]
    pub use crate::{File, FileRules, MultipartForm, MultipartFormError, ValidMultipart};
    #[cfg(feature = "http")]
    pub use crate::{ValidForm, ValidJson};
    pub use crate::{Validate, ValidatorValidate, validator};
}

#[cfg(all(test, feature = "multipart"))]
#[path = "../tests/unit/lib.rs"]
mod tests;
