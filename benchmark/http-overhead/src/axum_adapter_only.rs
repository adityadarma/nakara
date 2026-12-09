use axum::{Router, body::Body, extract::Request, response::Response};
use nakara_http::contract;
use http_body_util::BodyExt;

#[tokio::main]
async fn main() {
    let port = std::env::var("BENCHMARK_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3201_u16);
    let router = Router::new().fallback(|request: Request| async move {
        let (parts, body) = request.into_parts();
        let body = body
            .collect()
            .await
            .map(|value| value.to_bytes())
            .unwrap_or_default();
        let request = contract::Request::new(parts, body);
        std::hint::black_box(&request);
        let mut response = ::http::Response::new(bytes::Bytes::from_static(b"pong"));
        response.headers_mut().insert(
            ::http::header::CONTENT_TYPE,
            ::http::HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        let (parts, body) = response.into_parts();
        Response::from_parts(parts, Body::from(body))
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("benchmark port must be available");
    axum::serve(listener, router)
        .await
        .expect("benchmark server must run");
}
