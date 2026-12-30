use std::net::SocketAddr;

use axum::{
    Router,
    body::{Body, HttpBody},
    extract::ConnectInfo,
    response::Response,
};
use http_body_util::BodyExt;

use super::{HttpServerAdapter, HttpService, ServeFuture};
use crate::contract::{self, DEFAULT_BODY_LIMIT};

/// Built-in Axum/Tokio server adapter, enabled by the default `axum` feature.
#[derive(Clone, Copy, Debug, Default)]
pub struct AxumAdapter;

impl AxumAdapter {
    /// An Axum router that forwards every request to `service`. Use it to
    /// embed a Nakara application in an existing Axum server or to drive it
    /// with `tower::ServiceExt::oneshot` in tests.
    pub fn router(service: HttpService) -> Router {
        Router::new().fallback(move |request: axum::extract::Request| {
            let service = service.clone();
            async move {
                let (mut parts, body) = request.into_parts();
                // A layer in front of this router that trusts its proxy may
                // have set the address already; the socket does not replace it.
                if parts.extensions.get::<contract::ClientAddress>().is_none()
                    && let Some(address) = parts
                        .extensions
                        .get::<ConnectInfo<SocketAddr>>()
                        .map(|info| info.0.ip().to_string())
                {
                    parts.extensions.insert(contract::ClientAddress(address));
                }
                let body = if body.is_end_stream() {
                    bytes::Bytes::new()
                } else {
                    match body.collect().await {
                        Ok(value) => {
                            let bytes = value.to_bytes();
                            if bytes.len() > DEFAULT_BODY_LIMIT {
                                return into_axum(service.reject(
                                    &parts,
                                    ::http::StatusCode::PAYLOAD_TOO_LARGE,
                                    "request body too large",
                                ));
                            }
                            bytes
                        }
                        Err(_) => {
                            return into_axum(service.reject(
                                &parts,
                                ::http::StatusCode::BAD_REQUEST,
                                "invalid request body",
                            ));
                        }
                    }
                };
                into_axum(service.call(contract::Request::new(parts, body)).await)
            }
        })
    }
}

fn into_axum(response: contract::HttpResponse) -> Response {
    let (parts, body) = response.into_parts();
    Response::from_parts(parts, Body::from(body))
}

impl HttpServerAdapter for AxumAdapter {
    fn name(&self) -> &'static str {
        "axum"
    }

    fn serve<'a>(&'a self, address: &'a str, service: HttpService) -> ServeFuture<'a> {
        Box::pin(async move {
            let listener = tokio::net::TcpListener::bind(address).await?;
            axum::serve(
                listener,
                Self::router(service).into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(shutdown_signal())
            .await
        })
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
    tracing::info!("shutdown signal received");
}

#[cfg(test)]
#[path = "../../tests/unit/adapter/axum.rs"]
mod tests;
