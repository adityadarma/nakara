use nakara_core::Container;
use nakara_http::HttpError;
use nakara_http::contract::header;
use nakara_http::contract::{HeaderValue, Method};

use crate::{Session, SessionManager, supplied_csrf_token};

/// Backend-neutral session persistence middleware.
pub async fn start_http(
    container: Container,
    mut request: nakara_http::contract::HttpRequest,
    next: nakara_http::Next,
) -> nakara_http::Response {
    let Some(manager) = container.get::<SessionManager>() else {
        return nakara_http::IntoResponse::into_response(HttpError::Internal(
            "SessionManager is not registered; add SessionModule".into(),
        ));
    };
    let cookie = manager
        .cookie_value(&request.parts.headers)
        .map(str::to_owned);
    let session = match manager.load(cookie.as_deref()).await {
        Ok(session) => session,
        Err(error) => return nakara_http::IntoResponse::into_response(HttpError::from(error)),
    };
    request.parts.extensions.insert(session.clone());
    let mut response = next.run(request).await;
    match manager.save(&session).await {
        Ok(Some(cookie)) => match HeaderValue::from_str(&cookie) {
            Ok(value) => {
                response.headers_mut().append(header::SET_COOKIE, value);
            }
            Err(error) => {
                return nakara_http::IntoResponse::into_response(HttpError::Internal(format!(
                    "session cookie: {error}"
                )));
            }
        },
        Ok(None) => {}
        Err(error) => return nakara_http::IntoResponse::into_response(HttpError::from(error)),
    }
    response
}

/// Backend-neutral CSRF verification. It must run inside [`start_http`].
pub async fn verify_csrf_http(
    request: nakara_http::contract::HttpRequest,
    next: nakara_http::Next,
) -> nakara_http::Response {
    if matches!(
        request.parts.method,
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(request).await;
    }
    let Some(session) = request.parts.extensions.get::<Session>() else {
        return nakara_http::IntoResponse::into_response(HttpError::Internal(
            "verify_csrf must run inside the session start middleware".into(),
        ));
    };
    let has_bearer = request
        .parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .strip_prefix("Bearer ")
                .is_some_and(|token| !token.is_empty())
        });
    if session.is_loaded() && !has_bearer {
        let supplied = supplied_csrf_token(&request.parts.headers, Some(&request.body[..]));
        if !session.verify_token(supplied.as_deref()) {
            return nakara_http::IntoResponse::into_response(HttpError::Forbidden(
                "CSRF token mismatch".into(),
            ));
        }
    }
    next.run(request).await
}

#[cfg(test)]
#[path = "../tests/unit/middleware.rs"]
mod tests;
