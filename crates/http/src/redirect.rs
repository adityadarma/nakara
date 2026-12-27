use crate::{
    HttpError, IntoResponse, Response, StatusCode,
    contract::{HeaderValue, header},
};

/// A `303 See Other` response to `location`, the redirect to send after a form
/// post. A `location` that is not a valid header value becomes a generic 500.
pub fn redirect(location: &str) -> Response {
    match HeaderValue::from_str(location) {
        Ok(value) => {
            let mut response = StatusCode::SEE_OTHER.into_response();
            response.headers_mut().insert(header::LOCATION, value);
            response
        }
        Err(error) => HttpError::internal(error).into_response(),
    }
}

#[cfg(test)]
#[path = "../tests/unit/redirect.rs"]
mod tests;
