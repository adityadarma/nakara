use std::{any::Any, future::Future, pin::Pin, sync::Arc};

use nakara_authentication::{Auth, AuthError, Authenticatable};
use nakara_core::Container;
use nakara_http::contract::{FromRequestParts as ContractFromRequestParts, RequestParts};

use crate::{Decision, Denied, Gate};

impl From<Denied> for AuthError {
    fn from(denied: Denied) -> Self {
        AuthError::Forbidden {
            message: denied.message().to_owned(),
        }
    }
}

/// The `Gate` of the application together with the authenticated user of
/// the request. Extract it in a handler:
///
/// ```ignore
/// async fn update(authz: Authz<User>, Path(id): Path<i64>) -> HttpResult<Json<Post>> {
///     let post = Post::find(id).await?;
///     authz.authorize_for("edit-post", &post).await?;
///     // ...
/// }
/// ```
///
/// The user is the one `auth` accepted; without `auth` on the route, the
/// extractor authenticates with the default guard. A request without a user
/// is rejected with 401, and the `Gate` must be bound in the container
/// (`HttpKernel::bind(gate)`), or the rejection is a 500.
pub struct Authz<U: Authenticatable> {
    gate: Arc<Gate<U>>,
    user: U,
}

impl<U: Authenticatable> Authz<U> {
    pub fn user(&self) -> &U {
        &self.user
    }

    pub fn into_user(self) -> U {
        self.user
    }

    pub fn gate(&self) -> &Gate<U> {
        &self.gate
    }

    pub async fn inspect(&self, ability: &str) -> Decision {
        self.gate.inspect(&self.user, ability).await
    }

    pub async fn inspect_for<R: Any + Send + Sync>(&self, ability: &str, resource: &R) -> Decision {
        self.gate.inspect_for(&self.user, ability, resource).await
    }

    pub async fn allows(&self, ability: &str) -> bool {
        self.gate.allows(&self.user, ability).await
    }

    pub async fn allows_for<R: Any + Send + Sync>(&self, ability: &str, resource: &R) -> bool {
        self.gate.allows_for(&self.user, ability, resource).await
    }

    pub async fn denies(&self, ability: &str) -> bool {
        self.gate.denies(&self.user, ability).await
    }

    pub async fn denies_for<R: Any + Send + Sync>(&self, ability: &str, resource: &R) -> bool {
        self.gate.denies_for(&self.user, ability, resource).await
    }

    /// `Ok` when allowed, else `AuthError::Forbidden` (403) with the message
    /// of the denial.
    pub async fn authorize(&self, ability: &str) -> Result<(), AuthError> {
        Ok(self.gate.authorize(&self.user, ability).await?)
    }

    pub async fn authorize_for<R: Any + Send + Sync>(
        &self,
        ability: &str,
        resource: &R,
    ) -> Result<(), AuthError> {
        Ok(self
            .gate
            .authorize_for(&self.user, ability, resource)
            .await?)
    }
}

impl<U: Authenticatable> ContractFromRequestParts<Container> for Authz<U> {
    type Rejection = AuthError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        container: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            let gate = container
                .get::<Gate<U>>()
                .ok_or_else(|| AuthError::Internal("Gate is not bound".into()))?;
            let existing = parts.extensions.get::<U>().cloned();
            let user = match existing {
                Some(user) => user,
                None => {
                    <Auth<U> as ContractFromRequestParts<Container>>::from_request_parts(
                        parts, container,
                    )
                    .await?
                    .authenticate()
                    .await?
                }
            };
            Ok(Self { gate, user })
        })
    }
}
