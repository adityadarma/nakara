use axum::{
    Router,
    body::Body,
    http::{HeaderValue, Request},
    middleware::Next,
    response::Response,
    routing::get,
};

const REQUEST_ID: &str = "x-request-id";

async fn correlation(request: Request<Body>, next: Next) -> Response {
    let id = request
        .headers()
        .get(REQUEST_ID)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        REQUEST_ID,
        HeaderValue::from_str(&id).expect("UUID is a header value"),
    );
    response
}

#[tokio::main]
async fn main() {
    let port = std::env::var("BENCHMARK_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3201_u16);
    let router = Router::new()
        .route("/ping", get(|| async { "pong" }))
        .layer(axum::middleware::from_fn(correlation));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("benchmark port must be available");
    axum::serve(listener, router)
        .await
        .expect("benchmark server must run");
}
