//! Server-neutral HTTP primitives and extension contracts.
//!
//! Always compiled, also with `default-features = false`: this module never
//! depends on Axum, Tokio, or another server. Server adapters translate their
//! native request/response pipeline to these values, so feature crates
//! (`authentication`, `session`, `validation`) depend on `nakara-http` without
//! selecting an adapter.

use bytes::Bytes;
use std::{future::Future, pin::Pin};

pub use ::http::{
    Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, Version, header,
    request::Parts as RequestParts, response::Parts as ResponseParts,
};

/// The IP address of the connection that sent the request, without the port.
/// The built-in adapters put it in the request extensions from the socket.
/// Nothing reads `X-Forwarded-For`: behind a proxy, a middleware that trusts
/// its own proxy replaces this extension before `throttle` runs, or the
/// application keys the limit with `Throttle::by`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientAddress(pub String);

/// A server-neutral HTTP request. The adapter chooses the concrete body type.
#[derive(Debug)]
pub struct Request<B> {
    pub parts: RequestParts,
    pub body: B,
}

impl<B> Request<B> {
    pub fn new(parts: RequestParts, body: B) -> Self {
        Self { parts, body }
    }

    pub fn into_parts(self) -> (RequestParts, B) {
        (self.parts, self.body)
    }
}

/// A server-neutral HTTP response. The adapter chooses the concrete body type.
#[derive(Debug)]
pub struct Response<B> {
    pub parts: ResponseParts,
    pub body: B,
}

impl<B> Response<B> {
    pub fn new(parts: ResponseParts, body: B) -> Self {
        Self { parts, body }
    }

    pub fn into_parts(self) -> (ResponseParts, B) {
        (self.parts, self.body)
    }
}

impl<B> Response<B> {
    pub fn headers_mut(&mut self) -> &mut HeaderMap {
        &mut self.parts.headers
    }
    pub fn headers(&self) -> &HeaderMap {
        &self.parts.headers
    }
}

/// Extracts an application value from request parts.
pub trait FromRequestParts<S>: Sized {
    type Rejection;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        state: &'a S,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>>;
}

/// Extracts an application value from a complete request.
pub trait FromRequest<S, B>: Sized {
    type Rejection;

    fn from_request<'a>(
        request: Request<B>,
        state: &'a S,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>>
    where
        B: Send + 'a;
}

/// Converts a controller value into an adapter-neutral response.
pub trait IntoResponse<B> {
    fn into_response(self) -> Response<B>;
}

/// The buffered body used by Nakara's built-in dispatcher. Adapters must
/// enforce [`DEFAULT_BODY_LIMIT`] while converting their native body.
pub type Body = Bytes;
pub const DEFAULT_BODY_LIMIT: usize = 2 * 1024 * 1024;

pub type HttpRequest = Request<Body>;
pub type HttpResponse = Response<Body>;

impl<B> IntoResponse<B> for Response<B> {
    fn into_response(self) -> Response<B> {
        self
    }
}
