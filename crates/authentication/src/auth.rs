use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use nakara_core::Container;
use nakara_http::contract::{
    FromRequestParts as ContractFromRequestParts, HeaderMap, RequestParts,
};

use crate::{AuthError, AuthEvent, AuthManager, AuthTicket, Authenticatable, Guard};

type Cache<U> = Arc<Mutex<HashMap<String, Option<U>>>>;

/// Shared through request extensions, so middleware and handlers that build
/// their own `Auth` for the same request reuse one lookup per guard.
#[derive(Clone)]
struct RequestCache<U>(Cache<U>);

/// Authentication for one request and one guard. Extract it in a handler, or build it in
/// middleware with `Auth::new`. Starts on the default guard; switch with
/// `use_guard`. The authenticated user is cached per guard for the request.
pub struct Auth<U: Authenticatable> {
    manager: Arc<AuthManager<U>>,
    guard: String,
    parts: Arc<RequestParts>,
    cache: Cache<U>,
}

impl<U: Authenticatable> Clone for Auth<U> {
    fn clone(&self) -> Self {
        Self {
            manager: self.manager.clone(),
            guard: self.guard.clone(),
            parts: self.parts.clone(),
            cache: self.cache.clone(),
        }
    }
}

impl<U: Authenticatable> Auth<U> {
    pub fn new(manager: Arc<AuthManager<U>>, parts: &mut RequestParts) -> Self {
        let cache = match parts.extensions.get::<RequestCache<U>>() {
            Some(cache) => cache.0.clone(),
            None => {
                let cache = Cache::<U>::default();
                parts.extensions.insert(RequestCache(cache.clone()));
                cache
            }
        };
        Self {
            guard: manager.default_guard().to_owned(),
            manager,
            parts: Arc::new(parts.clone()),
            cache,
        }
    }

    pub fn manager(&self) -> &AuthManager<U> {
        &self.manager
    }

    /// Name of the guard this `Auth` uses.
    pub fn guard_name(&self) -> &str {
        &self.guard
    }

    /// The same request on another guard (`auth.use('web')`, `Auth::guard('web')`).
    pub fn use_guard(&self, name: &str) -> Result<Self, AuthError> {
        if self.manager.guard(name).is_none() {
            return Err(AuthError::UnknownGuard(name.to_owned()));
        }
        Ok(Self {
            guard: name.to_owned(),
            ..self.clone()
        })
    }

    fn driver(&self) -> &dyn Guard<U> {
        self.manager
            .guard(&self.guard)
            .expect("guard name was checked when this Auth was created")
    }

    fn cached(&self) -> Option<Option<U>> {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&self.guard)
            .cloned()
    }

    fn store(&self, user: Option<U>) {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(self.guard.clone(), user);
    }

    fn unauthorized(&self) -> AuthError {
        AuthError::Unauthorized {
            guard: self.guard.clone(),
            challenge: self.driver().challenge(),
        }
    }

    fn ensure(&self, supported: bool, action: &'static str) -> Result<(), AuthError> {
        if supported {
            Ok(())
        } else {
            Err(AuthError::Unsupported {
                guard: self.guard.clone(),
                action,
            })
        }
    }

    /// Whether this guard already checked the request.
    pub fn authentication_attempted(&self) -> bool {
        self.cached().is_some()
    }

    /// The authenticated user, or `None` for a guest. Checked once per
    /// request and guard; later calls return the cached result.
    pub async fn user(&self) -> Result<Option<U>, AuthError> {
        if let Some(user) = self.cached() {
            return Ok(user);
        }
        let user = self.driver().authenticate(&self.parts).await?;
        if let Some(user) = &user {
            self.manager.emit(&AuthEvent::Authenticated {
                guard: &self.guard,
                user,
            });
        }
        self.store(user.clone());
        Ok(user)
    }

    pub async fn check(&self) -> Result<bool, AuthError> {
        Ok(self.user().await?.is_some())
    }

    pub async fn guest(&self) -> Result<bool, AuthError> {
        Ok(!self.check().await?)
    }

    pub async fn id(&self) -> Result<Option<U::Id>, AuthError> {
        Ok(self.user().await?.map(|user| user.auth_id()))
    }

    /// The user, or `AuthError::Unauthorized`.
    pub async fn authenticate(&self) -> Result<U, AuthError> {
        self.user().await?.ok_or_else(|| self.unauthorized())
    }

    /// The first of `guards` that authenticates the request, returned with an
    /// `Auth` bound to that guard.
    pub async fn authenticate_using(&self, guards: &[&str]) -> Result<(Self, U), AuthError> {
        let mut last = None;
        for name in guards {
            let auth = self.use_guard(name)?;
            if let Some(user) = auth.user().await? {
                return Ok((auth, user));
            }
            last = Some(auth);
        }
        Err(last.as_ref().unwrap_or(self).unauthorized())
    }

    /// Validates request state required before credentials are checked or a
    /// user is created. Session guards require a matching CSRF token even
    /// for a guest's first login/register request; stateless guards do not.
    pub async fn validate_login_request(&self) -> Result<(), AuthError> {
        self.ensure(self.driver().supports_login(), "login")?;
        self.driver().validate_login_request(&self.parts).await
    }

    /// Checks credentials without logging in.
    pub async fn validate(&self, uid: &str, password: &str) -> Result<bool, AuthError> {
        Ok(self
            .manager
            .provider_for_guard(&self.guard)
            .verify_credentials(uid, password)
            .await?
            .is_some())
    }

    /// Checks credentials and logs in. Emits
    /// `Attempting`, then `Failed` or `Login`.
    pub async fn attempt(
        &self,
        uid: &str,
        password: &str,
        remember: bool,
    ) -> Result<(U, AuthTicket), AuthError> {
        self.validate_login_request().await?;
        self.manager.emit(&AuthEvent::Attempting {
            guard: &self.guard,
            uid,
            remember,
        });
        let Some(user) = self
            .manager
            .provider_for_guard(&self.guard)
            .verify_credentials(uid, password)
            .await?
        else {
            self.manager.emit(&AuthEvent::Failed {
                guard: &self.guard,
                uid,
            });
            return Err(AuthError::InvalidCredentials);
        };
        let ticket = self.login(&user, remember).await?;
        Ok((user, ticket))
    }

    /// Issues a credential for an already verified user, for example right
    /// after registration. The user counts as authenticated for the rest of
    /// this request.
    pub async fn login(&self, user: &U, remember: bool) -> Result<AuthTicket, AuthError> {
        self.validate_login_request().await?;
        let ticket = self.driver().login(&self.parts, user, remember).await?;
        self.store(Some(user.clone()));
        self.manager.emit(&AuthEvent::Login {
            guard: &self.guard,
            user,
            remember,
        });
        Ok(ticket)
    }

    /// `Ok(None)` when no user has this id.
    pub async fn login_using_id(
        &self,
        id: U::Id,
        remember: bool,
    ) -> Result<Option<(U, AuthTicket)>, AuthError> {
        let Some(user) = self
            .manager
            .provider_for_guard(&self.guard)
            .find_by_id(id)
            .await?
        else {
            return Ok(None);
        };
        let ticket = self.login(&user, remember).await?;
        Ok(Some((user, ticket)))
    }

    /// Revokes the request's credential. Fails with `Unsupported` for guards
    /// that cannot revoke (basic) and `Unauthorized` without a valid
    /// credential. The ticket carries cookies to clear.
    pub async fn logout(&self) -> Result<AuthTicket, AuthError> {
        self.ensure(self.driver().supports_logout(), "logout")?;
        let user = self.authenticate().await?;
        let ticket = self.driver().logout(&self.parts).await?;
        self.store(None);
        self.manager.emit(&AuthEvent::Logout {
            guard: &self.guard,
            user: &user,
        });
        Ok(ticket)
    }

    /// Request headers that authenticate as `user` on this guard, for tests.
    pub async fn authenticate_as_client(&self, user: &U) -> Result<HeaderMap, AuthError> {
        self.driver().authenticate_as_client(user).await
    }
}

impl<U: Authenticatable> ContractFromRequestParts<Container> for Auth<U> {
    type Rejection = AuthError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        container: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let manager = container
                .get::<AuthManager<U>>()
                .ok_or_else(|| AuthError::Internal("AuthManager is not bound".into()))?;
            Ok(Self::new(manager, parts))
        })
    }
}

#[cfg(all(test, feature = "session"))]
#[path = "../tests/unit/auth.rs"]
mod tests;
