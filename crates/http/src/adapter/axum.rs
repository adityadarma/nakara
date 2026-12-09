use axum::{
    Router,
    body::{Body, HttpBody},
    response::{IntoResponse, Response},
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
                let (parts, body) = request.into_parts();
                let body = if body.is_end_stream() {
                    bytes::Bytes::new()
                } else {
                    match body.collect().await {
                        Ok(value) => {
                            let bytes = value.to_bytes();
                            if bytes.len() > DEFAULT_BODY_LIMIT {
                                return (
                                    ::http::StatusCode::PAYLOAD_TOO_LARGE,
                                    "request body too large",
                                )
                                    .into_response();
                            }
                            bytes
                        }
                        Err(_) => {
                            return (::http::StatusCode::BAD_REQUEST, "invalid request body")
                                .into_response();
                        }
                    }
                };
                let response = service.call(contract::Request::new(parts, body)).await;
                let (parts, body) = response.into_parts();
                Response::from_parts(parts, Body::from(body))
            }
        })
    }
}

impl HttpServerAdapter for AxumAdapter {
    fn name(&self) -> &'static str {
        "axum"
    }

    fn serve<'a>(&'a self, address: &'a str, service: HttpService) -> ServeFuture<'a> {
        Box::pin(async move {
            let listener = tokio::net::TcpListener::bind(address).await?;
            axum::serve(listener, Self::router(service))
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
