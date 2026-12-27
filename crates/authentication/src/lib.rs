//! Authentication with named guards and configurable drivers:
//!
//! - `Guard<U>`: a driver contract (`token`, `session`, `basic`, or custom
//!   through `AuthManagerBuilder::extend`). The `session` driver keeps its
//!   user in `nakara_session::Session`;
//! - `UserProvider<U>` and `Authenticatable`: how guards find and verify users;
//! - `AuthManager<U>`: named guards from `AuthConfig`, plus event listeners;
//! - `Auth<U>`: per-request API (`check`, `user`, `attempt`, `login`, `logout`, ...);
//! - `auth`, `guest`: route middleware (`abilities` and `ability` are in
//!   `nakara-authorization`);
//! - `ThrottleConfig`: limits on failed logins.

mod auth;
mod commands;
mod config;
mod driver;
mod error;
mod event;
mod extractor;
mod manager;
mod middleware;
mod provider;
mod store;
#[cfg(test)]
#[path = "../tests/unit/testing.rs"]
mod testing;
mod throttle;

pub use auth::Auth;
pub use commands::PruneTokens;
pub use config::{
    AuthConfig, BasicDriverConfig, DatabaseProviderConfig, DriverConfig, GuardConfig,
    ProviderConfig, SessionDriverConfig, ThrottleConfig, TokenDriverConfig, TokenExpiry,
};
#[cfg(feature = "session")]
pub use driver::SessionGuard;
pub use driver::{
    AccessTokens, AuthTicket, BasicGuard, Expires, Guard, IssuedToken, TokenGuard, TokenResponse,
};
pub use error::{AuthError, AuthFuture};
pub use event::AuthEvent;
pub use extractor::{CurrentUser, GuardName, GuardUser};
pub use manager::{AuthManager, AuthManagerBuilder, GuardContext};
pub use middleware::{AuthenticatedGuard, auth, guest};
pub use nakara_authentication_macros::Authenticatable;
pub use provider::{Authenticatable, UserProvider};
pub use store::{AccessToken, CredentialStore, NewAccessToken, StoreFuture};
pub use throttle::{ClientAddress, MemoryThrottleStore, ThrottleStore, Throttler};

/// The logged-in user of an [`Auth`], or an early `return Ok(response)` from the
/// handler: a redirect to the second argument for a guest.
///
/// ```ignore
/// let me = nakara::authentication::user!(auth, "/login");
/// ```
#[macro_export]
macro_rules! user {
    ($auth:expr, $to:expr) => {
        match $auth.user_or_redirect($to).await {
            Ok(user) => user,
            Err(response) => return Ok(*response),
        }
    };
}

pub mod prelude {
    #[cfg(feature = "session")]
    pub use crate::SessionGuard;
    pub use crate::{
        AccessToken, AccessTokens, Auth, AuthConfig, AuthError, AuthEvent, AuthFuture, AuthManager,
        AuthManagerBuilder, AuthTicket, Authenticatable, BasicDriverConfig, BasicGuard,
        CredentialStore, CurrentUser, DatabaseProviderConfig, DriverConfig, Guard, GuardConfig,
        GuardContext, GuardName, GuardUser, IssuedToken, ProviderConfig, SessionDriverConfig,
        TokenDriverConfig, TokenGuard, UserProvider,
    };
    pub use crate::{ThrottleConfig, TokenExpiry, TokenResponse};
}
