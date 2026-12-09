use nakara_http::{
    IntoResponse,
    contract::{Body, HttpResponse, Response},
    http::{HeaderValue, header},
};

/// An HTML body with `Content-Type: text/html; charset=utf-8`.
pub struct Html(pub String);

impl IntoResponse for Html {
    fn into_response(self) -> HttpResponse {
        let mut response = nakara_http::http::Response::new(Body::from(self.0));
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        let (parts, body) = response.into_parts();
        Response::new(parts, body)
    }
}
