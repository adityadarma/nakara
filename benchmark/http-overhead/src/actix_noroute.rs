use actix_web::{App, HttpServer, web};

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let port = std::env::var("BENCHMARK_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3201_u16);
    HttpServer::new(|| App::new().default_service(web::to(|| async { "pong" })))
        .bind(("127.0.0.1", port))?
        .run()
        .await
}
