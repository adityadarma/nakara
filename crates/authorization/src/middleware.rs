//! Route middleware that runs after `nakara_authentication::auth`.
//! `abilities` and `ability` check the abilities of the credential it
//! accepted; `can` asks the application's `Gate`:
//!
//! ```ignore
//! HttpKernel::new(app)
//!     .bind(gate)
//!     .middleware_group("api", [auth::<User>(["api"])])
//!     .append_to_group("api", abilities::<User>(["orders:read"]))
//!     .append_to_group("api", can::<User>("view-dashboard"));
//! ```

use std::sync::Arc;

use nakara_authentication::{Auth, AuthError, AuthManager, Authenticatable, AuthenticatedGuard};
use nakara_http::{
    HttpMiddleware, IntoResponse, Next,
    contract::{HttpRequest, HttpResponse},
};

use crate::Gate;

fn names(list: impl IntoIterator<Item = impl Into<String>>) -> Arc<Vec<String>> {
    Arc::new(list.into_iter().map(Into::into).collect())
}

/// Requires every ability in `list`. Runs after `auth`; without it the
/// request gets a 401. Session and basic password credentials hold every
/// ability, tokens only those they were issued with. A missing ability is a
/// 403 with `WWW-Authenticate: Bearer error="insufficient_scope"`.
pub fn abilities<U: Authenticatable>(
    list: impl IntoIterator<Item = impl Into<String>>,
) -> HttpMiddleware {
    HttpMiddleware::state((names(list), true), check_abilities::<U>).named("abilities")
}

/// Like `abilities`, but at least one ability of `list` is enough.
pub fn ability<U: Authenticatable>(
    list: impl IntoIterator<Item = impl Into<String>>,
) -> HttpMiddleware {
    HttpMiddleware::state((names(list), false), check_abilities::<U>).named("ability")
}

/// Requires the `Gate` to allow `ability`, an ability defined without a
/// resource. Runs after `auth`; without it the request gets a 401. A denial
/// is a 403 whose body is the message of the denial. The `Gate` must be bound
/// with `HttpKernel::bind`. This checks what the user may do; `abilities`
/// checks what the access token may do. Abilities on a resource are checked
/// in the handler with `Authz`.
pub fn can<U: Authenticatable>(ability: impl Into<String>) -> HttpMiddleware {
    HttpMiddleware::state(Arc::<str>::from(ability.into()), check_can::<U>).named("can")
}

async fn check_can<U: Authenticatable>(
    ability: Arc<str>,
    request: HttpRequest,
    next: Next,
) -> HttpResponse {
    let Some(gate) = next.container().get::<Gate<U>>() else {
        return AuthError::Internal("Gate is not bound".into()).into_response();
    };
    let Some(user) = request.parts.extensions.get::<U>().cloned() else {
        return AuthError::Unauthorized {
            guard: String::new(),
            challenge: None,
        }
        .into_response();
    };
    match gate.authorize(&user, &ability).await {
        Ok(()) => next.run(request).await,
        Err(denied) => AuthError::from(denied).into_response(),
    }
}

async fn check_abilities<U: Authenticatable>(
    (list, all): (Arc<Vec<String>>, bool),
    mut request: HttpRequest,
    next: Next,
) -> HttpResponse {
    let Some(manager) = next.container().get::<AuthManager<U>>() else {
        return AuthError::Internal("AuthManager is not bound".into()).into_response();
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

#[cfg(test)]
#[path = "../tests/unit/middleware.rs"]
mod tests;
