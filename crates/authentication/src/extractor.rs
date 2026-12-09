use std::marker::PhantomData;

use nakara_core::Container;
use nakara_http::contract::{FromRequestParts as ContractFromRequestParts, RequestParts};

use crate::{Auth, AuthError, Authenticatable};

/// The user authenticated by the default guard; 401 otherwise.
pub struct CurrentUser<U>(pub U);

impl<U: Authenticatable> ContractFromRequestParts<Container> for CurrentUser<U> {
    type Rejection = AuthError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        container: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let auth = <Auth<U> as ContractFromRequestParts<Container>>::from_request_parts(
                parts, container,
            )
            .await?;
            Ok(Self(auth.authenticate().await?))
        })
    }
}

/// Names a configured guard for `GuardUser`.
pub trait GuardName: 'static {
    const NAME: &'static str;
}

/// The user authenticated by one specific guard instead of the default:
///
/// ```ignore
/// struct Web;
/// impl GuardName for Web {
///     const NAME: &'static str = "web";
/// }
///
/// async fn dashboard(GuardUser { user, .. }: GuardUser<Web, User>) { /* ... */ }
/// ```
pub struct GuardUser<G: GuardName, U> {
    pub user: U,
    guard: PhantomData<fn() -> G>,
}

impl<G: GuardName, U: Authenticatable> ContractFromRequestParts<Container> for GuardUser<G, U> {
    type Rejection = AuthError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        container: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let auth = <Auth<U> as ContractFromRequestParts<Container>>::from_request_parts(
                parts, container,
            )
            .await?;
            Ok(Self {
                user: auth.use_guard(G::NAME)?.authenticate().await?,
                guard: PhantomData,
            })
        })
    }
}
