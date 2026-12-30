//! Nakara HTTP: server-neutral contract, router, middleware, controller
//! dispatch, and kernel. Only the server adapter depends on a web server;
//! the default `axum` feature provides `AxumAdapter` and the optional `actix`
//! feature provides `ActixAdapter`.

extern crate self as nakara_http;

pub mod contract;
mod dispatch;
mod error;
mod error_page;

mod adapter;
mod command;
mod event;
mod inject;
mod json_response;
mod kernel;
mod module;
mod multipart;
mod query;
mod redirect;
mod request;
#[cfg(feature = "scaffold")]
mod scaffold;
mod throttle;

/// The server-neutral `http` crate that the contract types come from, for
/// building requests in tests (`http::Request::builder()`).
pub use ::http;
#[cfg(feature = "actix")]
pub use adapter::ActixAdapter;
#[cfg(feature = "axum")]
pub use adapter::AxumAdapter;
pub use adapter::{HttpServerAdapter, HttpService, ServeFuture};
pub use command::{ConsoleServe, ServeCommand};
pub use contract::{ClientAddress, StatusCode};
pub use dispatch::{
    Extension, Form, IntoResponse, Json, Path, Response, RouteParams, State, form_field,
    is_form_content_type, require_json_content_type,
};
pub use error::{HttpError, HttpResult};
pub use error_page::{ErrorInfo, ErrorTemplates};
pub use event::{HttpEvent, RequestInfo};
pub use inject::Inject;
pub use json_response::JsonResponse;
pub use kernel::{HttpApplication, HttpKernel, ServerConfig};
pub use module::{AppRouter, HttpMiddleware, Next, Routes};
pub use multipart::{
    MultipartData, MultipartError, UploadedFile, is_multipart_content_type, multipart_data,
    multipart_field,
};
pub use nakara_core::{CorrelationId, Provider};
pub use nakara_http_macros::controller;
pub use query::Query;
pub use redirect::redirect;
pub use request::{REQUEST_EVENTS, REQUEST_ID_HEADER};
pub use throttle::{Hit, MemoryThrottleStore, Throttle, ThrottleFuture, ThrottleStore, throttle};

pub mod prelude {
    #[cfg(feature = "actix")]
    pub use crate::ActixAdapter;
    #[cfg(feature = "axum")]
    pub use crate::AxumAdapter;
    pub use crate::{
        ConsoleServe, CorrelationId, Extension, HttpApplication, HttpError, HttpKernel,
        HttpMiddleware, HttpResult, HttpServerAdapter, HttpService, Inject, IntoResponse, Json,
        JsonResponse, MultipartData, MultipartError, Next, Path, Provider, Query, REQUEST_EVENTS,
        REQUEST_ID_HEADER, Response, Routes, ServeCommand, ServerConfig, StatusCode, Throttle,
        UploadedFile, controller, throttle,
    };
}
