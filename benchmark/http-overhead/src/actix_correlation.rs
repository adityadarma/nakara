use actix_web::{
    App, Error, HttpServer,
    body::MessageBody,
    dev::{ServiceRequest, ServiceResponse},
    get,
    http::header::{HeaderName, HeaderValue},
    middleware::{Next, from_fn},
};

const REQUEST_ID: &str = "x-request-id";

async fn correlation(
    request: ServiceRequest,
    next: Next<impl MessageBody>,
) -> Result<ServiceResponse<impl MessageBody>, Error> {
    let id = request
        .headers()
        .get(REQUEST_ID)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut response = next.call(request).await?;
    response.headers_mut().insert(
        HeaderName::from_static(REQUEST_ID),
        HeaderValue::from_str(&id).expect("UUID is a header value"),
    );
    Ok(response)
}

#[get("/ping")]
async fn ping() -> &'static str {
    "pong"
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let port = std::env::var("BENCHMARK_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3201_u16);
    HttpServer::new(|| App::new().wrap(from_fn(correlation)).service(ping))
        .bind(("127.0.0.1", port))?
        .run()
        .await
}
