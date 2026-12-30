use actix_web::{
    App, HttpRequest, HttpResponse, HttpServer,
    http::header::{HeaderName as ActixHeaderName, HeaderValue as ActixHeaderValue},
    web,
};

use super::{HttpServerAdapter, HttpService, ServeFuture};
use crate::contract::{self, DEFAULT_BODY_LIMIT};

/// Optional Actix Web server adapter, enabled by the `actix` feature.
///
/// Actix runs its own Tokio current-thread workers, one per core. The
/// request pipeline runs on those workers; it is `Send`, so it does not depend
/// on that. Actix installs its own SIGINT/SIGTERM handler and shuts down
/// gracefully.
#[derive(Clone, Copy, Debug, Default)]
pub struct ActixAdapter;

impl ActixAdapter {
    /// Routes every request to `service`. Use it to embed a Nakara
    /// application in an existing Actix app (`App::new().configure(..)`) or to
    /// drive it with `actix_web::test` in tests.
    pub fn configure(service: HttpService) -> impl Fn(&mut web::ServiceConfig) + Clone {
        move |config| {
            let service = service.clone();
            config.default_service(web::to(
                move |request: HttpRequest, payload: web::Payload| {
                    let service = service.clone();
                    async move { handle(service, request, payload).await }
                },
            ));
        }
    }
}

impl HttpServerAdapter for ActixAdapter {
    fn name(&self) -> &'static str {
        "actix"
    }

    fn serve<'a>(&'a self, address: &'a str, service: HttpService) -> ServeFuture<'a> {
        Box::pin(async move {
            // `HttpServer` holds `Rc`s, so it must be dropped before the first
            // await for this future to stay `Send`; only the `Server` handle
            // is awaited.
            let server = {
                let configure = Self::configure(service);
                HttpServer::new(move || App::new().configure(configure.clone()))
                    .bind(address)?
                    .run()
            };
            server.await
        })
    }
}

async fn handle(service: HttpService, request: HttpRequest, payload: web::Payload) -> HttpResponse {
    let Some(mut contract_request) = into_contract(&request, bytes::Bytes::new()) else {
        return text(400, "invalid request");
    };
    let reject = |status: contract::StatusCode, message: &str| {
        from_contract(service.reject(&contract_request.parts, status, message))
    };
    match payload.to_bytes_limited(DEFAULT_BODY_LIMIT).await {
        Ok(Ok(bytes)) => contract_request.body = bytes,
        Ok(Err(_)) => {
            return reject(
                contract::StatusCode::PAYLOAD_TOO_LARGE,
                "request body could not be read",
            );
        }
        Err(_) => {
            return reject(
                contract::StatusCode::PAYLOAD_TOO_LARGE,
                "request body too large",
            );
        }
    }
    from_contract(service.call(contract_request).await)
}

fn text(status: u16, message: &'static str) -> HttpResponse {
    HttpResponse::build(actix_web::http::StatusCode::from_u16(status).expect("valid status"))
        .content_type("text/plain; charset=utf-8")
        .body(message)
}

/// Actix 4 uses `http` 0.2; Nakara uses `http` 1. The two share no types, so
/// the request is rebuilt from its parts.
fn into_contract(request: &HttpRequest, body: bytes::Bytes) -> Option<contract::HttpRequest> {
    let mut builder = ::http::Request::builder()
        .method(::http::Method::from_bytes(request.method().as_str().as_bytes()).ok()?)
        .uri(request.uri().to_string())
        .version(match request.version() {
            actix_web::http::Version::HTTP_09 => ::http::Version::HTTP_09,
            actix_web::http::Version::HTTP_10 => ::http::Version::HTTP_10,
            actix_web::http::Version::HTTP_2 => ::http::Version::HTTP_2,
            actix_web::http::Version::HTTP_3 => ::http::Version::HTTP_3,
            _ => ::http::Version::HTTP_11,
        });
    for (name, value) in request.headers() {
        builder = builder.header(
            ::http::HeaderName::from_bytes(name.as_str().as_bytes()).ok()?,
            ::http::HeaderValue::from_bytes(value.as_bytes()).ok()?,
        );
    }
    let (mut parts, ()) = builder.body(()).ok()?.into_parts();
    if let Some(address) = request.peer_addr() {
        parts
            .extensions
            .insert(contract::ClientAddress(address.ip().to_string()));
    }
    Some(contract::Request::new(parts, body))
}

fn from_contract(response: contract::HttpResponse) -> HttpResponse {
    let (parts, body) = response.into_parts();
    let status = actix_web::http::StatusCode::from_u16(parts.status.as_u16())
        .unwrap_or(actix_web::http::StatusCode::INTERNAL_SERVER_ERROR);
    let mut builder = HttpResponse::build(status);
    for (name, value) in &parts.headers {
        // Actix sets the length from the body it sends.
        if name == ::http::header::CONTENT_LENGTH {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            ActixHeaderName::from_bytes(name.as_str().as_bytes()),
            ActixHeaderValue::from_bytes(value.as_bytes()),
        ) {
            builder.append_header((name, value));
        }
    }
    builder.body(body)
}

#[cfg(test)]
#[path = "../../tests/unit/adapter/actix.rs"]
mod tests;
