//! Route middleware for authentication. Generic over the application's user
//! type, so declare them once:
//!
//! ```ignore
//! HttpKernel::new(app)
//!     .middleware_group("api", [auth::<User>(["api"])]);
//! router.get("/login", show).middleware(guest::<User>(["web"]));
//! ```
//!
//! `abilities` and `ability`, which check what a token may do, are in
//! `nakara-authorization` (feature `authentication`).

use std::sync::Arc;

use nakara_http::{
    HttpError, HttpMiddleware, IntoResponse, Next,
    contract::{HttpRequest, HttpResponse},
};

use crate::{Auth, AuthError, AuthManager, Authenticatable};

/// Request extension set by `auth`: the guard that authenticated the request.
/// `abilities` and `ability` read it. The authenticated user is stored
/// in the extensions too, as `U`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthenticatedGuard(pub String);

fn names(list: impl IntoIterator<Item = impl Into<String>>) -> Arc<Vec<String>> {
    Arc::new(list.into_iter().map(Into::into).collect())
}

fn manager<U: Authenticatable>(next: &Next) -> Result<Arc<AuthManager<U>>, AuthError> {
    next.container()
        .get::<AuthManager<U>>()
        .ok_or_else(|| AuthError::Internal("AuthManager is not bound".into()))
}

/// Requires a user authenticated by the first of `guards` that accepts the
/// request. Otherwise it answers with the 401 of the last guard, including
/// its `WWW-Authenticate` challenge. On success the guard name
/// (`AuthenticatedGuard`) and the user are added to the request extensions.
pub fn auth<U: Authenticatable>(
    guards: impl IntoIterator<Item = impl Into<String>>,
) -> HttpMiddleware {
    HttpMiddleware::state(names(guards), authenticate::<U>).named("auth")
}

async fn authenticate<U: Authenticatable>(
    guards: Arc<Vec<String>>,
    mut request: HttpRequest,
    next: Next,
) -> HttpResponse {
    let manager = match manager::<U>(&next) {
        Ok(manager) => manager,
        Err(error) => return error.into_response(),
    };
    let guards: Vec<&str> = guards.iter().map(String::as_str).collect();
    let found = Auth::new(manager, &mut request.parts)
        .authenticate_using(&guards)
        .await;
    match found {
        Ok((auth, user)) => {
            let extensions = &mut request.parts.extensions;
            extensions.insert(AuthenticatedGuard(auth.guard_name().to_owned()));
            extensions.insert(user);
            next.run(request).await
        }
        Err(error) => error.into_response(),
    }
}

/// Answers 403 when any of `guards` already authenticates the request, for
/// login and registration routes.
pub fn guest<U: Authenticatable>(
    guards: impl IntoIterator<Item = impl Into<String>>,
) -> HttpMiddleware {
    HttpMiddleware::state(names(guards), reject_authenticated::<U>).named("guest")
}

async fn reject_authenticated<U: Authenticatable>(
    guards: Arc<Vec<String>>,
    mut request: HttpRequest,
    next: Next,
) -> HttpResponse {
    let manager = match manager::<U>(&next) {
        Ok(manager) => manager,
        Err(error) => return error.into_response(),
    };
    let auth = Auth::new(manager, &mut request.parts);
    for name in guards.iter() {
        let checked = match auth.use_guard(name) {
            Ok(auth) => auth.check().await,
            Err(error) => Err(error),
        };
        match checked {
            Ok(false) => {}
            Ok(true) => {
                return HttpError::Forbidden("already authenticated".into()).into_response();
            }
            Err(error) => return error.into_response(),
        }
    }
    next.run(request).await
}
