use std::ops::{Deref, DerefMut};

use serde::Serialize;

use crate::{HttpError, IntoResponse, StatusCode, contract::HttpResponse, dispatch::response};

/// A JSON response. Return it from handlers that answer with JSON, and use
/// `Response` for HTML and redirects. A body that cannot be serialized becomes
/// the JSON 500 of `HttpError::Internal`, so the constructors never fail.
///
/// ```ignore
/// async fn show() -> HttpResult<JsonResponse> {
///     Ok(JsonResponse::ok(post))
/// }
/// ```
///
/// It dereferences to the underlying response, so headers can be added with
/// `response.headers_mut()`.
#[derive(Debug)]
pub struct JsonResponse(HttpResponse);

impl JsonResponse {
    /// `data` as a JSON body with `status`.
    pub fn new<T: Serialize>(status: StatusCode, data: T) -> Self {
        match serde_json::to_vec(&data) {
            Ok(body) => Self(response(status, body, Some("application/json"))),
            Err(error) => Self(HttpError::internal(error).into_response()),
        }
    }

    /// 200 with `data` as the body.
    pub fn ok<T: Serialize>(data: T) -> Self {
        Self::new(StatusCode::OK, data)
    }

    /// 201 with `data` as the body.
    pub fn created<T: Serialize>(data: T) -> Self {
        Self::new(StatusCode::CREATED, data)
    }

    /// 204 with no body.
    pub fn no_content() -> Self {
        Self(StatusCode::NO_CONTENT.into_response())
    }
}

impl Deref for JsonResponse {
    type Target = HttpResponse;

    fn deref(&self) -> &HttpResponse {
        &self.0
    }
}

impl DerefMut for JsonResponse {
    fn deref_mut(&mut self) -> &mut HttpResponse {
        &mut self.0
    }
}

impl From<JsonResponse> for HttpResponse {
    fn from(response: JsonResponse) -> Self {
        response.0
    }
}

impl IntoResponse for JsonResponse {
    fn into_response(self) -> HttpResponse {
        self.0
    }
}

#[cfg(test)]
#[path = "../tests/unit/json_response.rs"]
mod tests;
