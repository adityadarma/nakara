use std::{collections::HashMap, future::Future, pin::Pin, str::FromStr, sync::Arc};

use nakara_core::Container;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    HttpError,
    contract::{self, Body, HttpResponse, StatusCode},
};

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub(crate) type Endpoint =
    Arc<dyn Fn(contract::HttpRequest, Container) -> BoxFuture<HttpResponse> + Send + Sync>;

/// Matched route parameters in declaration order.
#[derive(Clone, Debug, Default)]
pub struct RouteParams(pub Vec<(String, String)>);

impl RouteParams {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn to_map(&self) -> HashMap<String, String> {
        self.0.iter().cloned().collect()
    }
}
pub struct Json<T>(pub T);
/// An `application/x-www-form-urlencoded` body, such as a plain HTML form.
pub struct Form<T>(pub T);
pub struct Path<T>(pub T);
pub struct Extension<T>(pub T);
pub struct State<T>(pub T);
pub type Response = HttpResponse;

pub(crate) fn response(
    status: StatusCode,
    bytes: impl Into<bytes::Bytes>,
    content_type: Option<&str>,
) -> HttpResponse {
    let mut response = ::http::Response::new(bytes.into());
    *response.status_mut() = status;
    if let Some(content_type) =
        content_type.and_then(|value| ::http::HeaderValue::from_str(value).ok())
    {
        response
            .headers_mut()
            .insert(::http::header::CONTENT_TYPE, content_type);
    }
    let (parts, body) = response.into_parts();
    contract::Response::new(parts, body)
}

pub trait IntoResponse {
    fn into_response(self) -> HttpResponse;
}
impl IntoResponse for HttpResponse {
    fn into_response(self) -> HttpResponse {
        self
    }
}
impl IntoResponse for String {
    fn into_response(self) -> HttpResponse {
        response(StatusCode::OK, self, Some("text/plain; charset=utf-8"))
    }
}
impl IntoResponse for &'static str {
    fn into_response(self) -> HttpResponse {
        self.to_owned().into_response()
    }
}
impl IntoResponse for StatusCode {
    fn into_response(self) -> HttpResponse {
        response(self, bytes::Bytes::new(), None)
    }
}
impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> HttpResponse {
        match serde_json::to_vec(&self.0) {
            Ok(body) => response(StatusCode::OK, body, Some("application/json")),
            Err(error) => HttpError::internal(error).into_response(),
        }
    }
}
impl<T: IntoResponse> IntoResponse for (StatusCode, T) {
    fn into_response(self) -> HttpResponse {
        let mut response = self.1.into_response();
        response.parts.status = self.0;
        response
    }
}
impl<T: IntoResponse, E: IntoResponse> IntoResponse for Result<T, E> {
    fn into_response(self) -> HttpResponse {
        match self {
            Ok(value) => value.into_response(),
            Err(error) => error.into_response(),
        }
    }
}
impl IntoResponse for HttpError {
    fn into_response(self) -> HttpResponse {
        let (status, body) = match self {
            HttpError::Unauthorized(message) => (
                StatusCode::UNAUTHORIZED,
                serde_json::json!({"error":{"message":message}}),
            ),
            HttpError::BadRequest(message) => (
                StatusCode::BAD_REQUEST,
                serde_json::json!({"error":{"message":message}}),
            ),
            HttpError::Forbidden(message) => (
                StatusCode::FORBIDDEN,
                serde_json::json!({"error":{"message":message}}),
            ),
            HttpError::Conflict(message) => (
                StatusCode::CONFLICT,
                serde_json::json!({"error":{"message":message}}),
            ),
            HttpError::NotFound(message) => (
                StatusCode::NOT_FOUND,
                serde_json::json!({"error":{"message":message}}),
            ),
            HttpError::UnsupportedMediaType(message) => (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                serde_json::json!({"error":{"message":message}}),
            ),
            HttpError::TooManyRequests(message) => (
                StatusCode::TOO_MANY_REQUESTS,
                serde_json::json!({"error":{"message":message}}),
            ),
            HttpError::Validation(errors) => {
                return response(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    serde_json::to_vec(
                        &serde_json::json!({"message":"validation failed","errors":errors}),
                    )
                    .unwrap(),
                    Some("application/json"),
                );
            }
            HttpError::WithHeaders { error, headers } => {
                let mut response = error.into_response();
                for name in headers.keys() {
                    response.headers_mut().remove(name);
                    for value in headers.get_all(name) {
                        response.headers_mut().append(name.clone(), value.clone());
                    }
                }
                return response;
            }
            HttpError::Internal(message) => {
                tracing::error!(message = %nakara_core::telemetry::redact_text(&message), "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    serde_json::json!({"error":{"message":"internal server error"}}),
                )
            }
        };
        response(
            status,
            serde_json::to_vec(&body).expect("JSON value serializes"),
            Some("application/json"),
        )
    }
}

impl<T: Clone + Send + Sync + 'static> contract::FromRequestParts<Container> for Extension<T> {
    type Rejection = HttpError;
    fn from_request_parts<'a>(
        parts: &'a mut contract::RequestParts,
        _: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            parts
                .extensions
                .get::<T>()
                .cloned()
                .map(Self)
                .ok_or_else(|| HttpError::Internal("required request extension is missing".into()))
        })
    }
}
impl<T: Clone + Send + Sync + 'static> contract::FromRequestParts<Container> for State<T> {
    type Rejection = HttpError;
    fn from_request_parts<'a>(
        _: &'a mut contract::RequestParts,
        state: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            state
                .resolve::<T>()
                .map(|value| Self((*value).clone()))
                .map_err(HttpError::from)
        })
    }
}
impl<T: FromStr + Send + 'static> contract::FromRequestParts<Container> for Path<T> {
    type Rejection = HttpError;
    fn from_request_parts<'a>(
        parts: &'a mut contract::RequestParts,
        _: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            let params = parts
                .extensions
                .get::<RouteParams>()
                .map(|params| params.0.as_slice())
                .unwrap_or_default();
            let value = match params {
                [(_, value)] => value,
                [] => return Err(HttpError::BadRequest("route parameter is missing".into())),
                _ => {
                    return Err(HttpError::Internal(
                        "Path<T> needs a route with exactly one parameter; use RouteParams".into(),
                    ));
                }
            };
            value
                .parse()
                .map(Self)
                .map_err(|_| HttpError::BadRequest("invalid route parameter".into()))
        })
    }
}
impl contract::FromRequestParts<Container> for RouteParams {
    type Rejection = HttpError;
    fn from_request_parts<'a>(
        parts: &'a mut contract::RequestParts,
        _: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            Ok(parts
                .extensions
                .get::<RouteParams>()
                .cloned()
                .unwrap_or_default())
        })
    }
}
impl<T: DeserializeOwned + Send + 'static> contract::FromRequestParts<Container> for Json<T> {
    type Rejection = HttpError;
    fn from_request_parts<'a>(
        parts: &'a mut contract::RequestParts,
        _: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            require_json_content_type(&parts.headers)?;
            let body = parts
                .extensions
                .get::<Body>()
                .ok_or_else(|| HttpError::BadRequest("request body is missing".into()))?;
            serde_json::from_slice(body)
                .map(Self)
                .map_err(|_| HttpError::BadRequest("invalid JSON request body".into()))
        })
    }
}

impl<T: DeserializeOwned + Send + 'static> contract::FromRequestParts<Container> for Form<T> {
    type Rejection = HttpError;
    fn from_request_parts<'a>(
        parts: &'a mut contract::RequestParts,
        _: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            if !is_form_content_type(&parts.headers) {
                return Err(HttpError::UnsupportedMediaType(
                    "expected `Content-Type: application/x-www-form-urlencoded`".into(),
                ));
            }
            let body = parts
                .extensions
                .get::<Body>()
                .ok_or_else(|| HttpError::BadRequest("request body is missing".into()))?;
            serde_urlencoded::from_bytes(body)
                .map(Self)
                .map_err(|_| HttpError::BadRequest("invalid form request body".into()))
        })
    }
}

/// True for `Content-Type: application/x-www-form-urlencoded`, with or
/// without parameters such as a charset.
pub fn is_form_content_type(headers: &contract::HeaderMap) -> bool {
    headers
        .get(::http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| {
            value
                .trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        })
}

/// The first value of `name` in a urlencoded body, or `None` when the body
/// is not valid urlencoded data or lacks the field. Middleware uses it to
/// read a form's `_token` before a handler runs.
pub fn form_field(body: &[u8], name: &str) -> Option<String> {
    serde_urlencoded::from_bytes::<Vec<(String, String)>>(body)
        .ok()?
        .into_iter()
        .find_map(|(key, value)| (key == name).then_some(value))
}

#[cfg(test)]
#[path = "../tests/unit/form.rs"]
mod form_tests;

/// Rejects a request whose `Content-Type` is not `application/json` or a
/// `+json` type, as Axum's `Json` extractor does.
pub fn require_json_content_type(headers: &contract::HeaderMap) -> Result<(), HttpError> {
    let is_json = headers
        .get(::http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .is_some_and(|value| value == "application/json" || value.ends_with("+json"));
    if is_json {
        Ok(())
    } else {
        Err(HttpError::UnsupportedMediaType(
            "expected `Content-Type: application/json`".into(),
        ))
    }
}

pub trait Handler<Args, S>: Clone + Send + Sync + 'static {
    type Output: IntoResponse;
    fn call(&self, args: Args) -> BoxFuture<Self::Output>;
}
macro_rules! handlers { ($(($($T:ident $v:ident),*)),*) => { $(impl<F,Fut,Out,$($T,)*> Handler<($($T,)*),Container> for F where F: Fn($($T),*) -> Fut + Clone + Send + Sync + 'static, Fut: Future<Output=Out> + Send + 'static, Out: IntoResponse + 'static, $($T: Send + 'static,)* { type Output=Out; fn call(&self,($($v,)*):($($T,)*))->BoxFuture<Out>{Box::pin((self)($($v),*))} })* }; }
handlers!(
    (),
    (A a),
    (A a, B b),
    (A a, B b, C c),
    (A a, B b, C c, D d),
    (A a, B b, C c, D d, E e),
    (A a, B b, C c, D d, E e, G g),
    (A a, B b, C c, D d, E e, G g, H h),
    (A a, B b, C c, D d, E e, G g, H h, I i)
);

pub trait Dispatch<Args>: Clone + Send + Sync + 'static {
    fn endpoint(self) -> Endpoint;
}
macro_rules! dispatch { ($(($($T:ident $v:ident),*)),*) => { $(impl<F,$($T,)*> Dispatch<($($T,)*)> for F where F: Handler<($($T,)*),Container>, $($T: contract::FromRequestParts<Container> + Send + 'static, <$T as contract::FromRequestParts<Container>>::Rejection: IntoResponse,)* { fn endpoint(self)->Endpoint { Arc::new(move |mut request,state| { let handler=self.clone(); Box::pin(async move { request.parts.extensions.insert(request.body.clone()); $(let $v=match <$T as contract::FromRequestParts<Container>>::from_request_parts(&mut request.parts,&state).await {Ok(value)=>value,Err(error)=>return error.into_response()};)* let _ = &state; handler.call(($($v,)* )).await.into_response() }) }) } })* }; }
dispatch!(
    (),
    (A a),
    (A a, B b),
    (A a, B b, C c),
    (A a, B b, C c, D d),
    (A a, B b, C c, D d, E e),
    (A a, B b, C c, D d, E e, G g),
    (A a, B b, C c, D d, E e, G g, H h),
    (A a, B b, C c, D d, E e, G g, H h, I i)
);
