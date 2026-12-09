use axum::{Router, routing::get};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let port = std::env::var("BENCHMARK_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3201_u16);
    let router = Router::new().route("/ping", get(|| async { "pong" }));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("benchmark port must be available");
    axum::serve(listener, router)
        .await
        .expect("benchmark server must run");
}
