//! Route middleware for authentication. Generic over the application's user
//! type, so declare them once:
//!
//! ```ignore
//! HttpKernel::new(app)
//!     .middleware_group("api", [auth::<User>(["api"])])
//!     .append_to_group("api", abilities::<User>(["orders:read"]));
//! router.get("/orders", list).middleware(ability::<User>(["orders:read", "orders:admin"]));
//! ```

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
    HttpMiddleware::state(names(guards), authenticate::<U>)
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
    HttpMiddleware::state(names(guards), reject_authenticated::<U>)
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

/// Requires every ability in `list`. Runs after `auth`; without it the
/// request gets a 401. Session and basic password credentials hold every
/// ability, tokens only those they were issued with. A missing ability is a
/// 403 with `WWW-Authenticate: Bearer error="insufficient_scope"`.
pub fn abilities<U: Authenticatable>(
    list: impl IntoIterator<Item = impl Into<String>>,
) -> HttpMiddleware {
    HttpMiddleware::state((names(list), true), check_abilities::<U>)
}

/// Like `abilities`, but at least one ability of `list` is enough.
pub fn ability<U: Authenticatable>(
    list: impl IntoIterator<Item = impl Into<String>>,
) -> HttpMiddleware {
    HttpMiddleware::state((names(list), false), check_abilities::<U>)
}

async fn check_abilities<U: Authenticatable>(
    (list, all): (Arc<Vec<String>>, bool),
    mut request: HttpRequest,
    next: Next,
) -> HttpResponse {
    let manager = match manager::<U>(&next) {
        Ok(manager) => manager,
        Err(error) => return error.into_response(),
    };
    let Some(guard) = request
        .parts
        .extensions
        .get::<AuthenticatedGuard>()
        .cloned()
    else {
        return AuthError::Unauthorized {
            guard: String::new(),
            challenge: None,
        }
        .into_response();
    };
    let auth = match Auth::new(manager, &mut request.parts).use_guard(&guard.0) {
        Ok(auth) => auth,
        Err(error) => return error.into_response(),
    };
    let needed: Vec<&str> = list.iter().map(String::as_str).collect();
    let result = if all {
        auth.require_abilities(&needed).await
    } else {
        auth.require_any_ability(&needed).await
    };
    match result {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}
