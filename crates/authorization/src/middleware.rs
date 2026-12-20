//! Route middleware that checks the abilities of the credential
//! `nakara_authentication::auth` accepted:
//!
//! ```ignore
//! HttpKernel::new(app)
//!     .middleware_group("api", [auth::<User>(["api"])])
//!     .append_to_group("api", abilities::<User>(["orders:read"]));
//! ```

use std::sync::Arc;

use nakara_authentication::{Auth, AuthError, AuthManager, Authenticatable, AuthenticatedGuard};
use nakara_http::{
    HttpMiddleware, IntoResponse, Next,
    contract::{HttpRequest, HttpResponse},
};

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
