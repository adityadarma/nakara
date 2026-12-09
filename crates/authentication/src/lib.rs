//! Authentication with named guards and configurable drivers:
//!
//! - `Guard<U>`: a driver contract (`token`, `session`, `basic`, or custom
//!   through `AuthManagerBuilder::extend`). The `session` driver keeps its
//!   user in `nakara_session::Session`;
//! - `UserProvider<U>` and `Authenticatable`: how guards find and verify users;
//! - `AuthManager<U>`: named guards from `AuthConfig`, plus event listeners;
//! - `Auth<U>`: per-request API (`check`, `user`, `attempt`, `login`, `logout`, ...).

mod auth;
mod config;
mod driver;
mod error;
mod event;
mod extractor;
mod manager;
mod provider;
mod store;
#[cfg(test)]
#[path = "../tests/unit/testing.rs"]
mod testing;

pub use auth::Auth;
pub use config::{
    AuthConfig, BasicDriverConfig, DatabaseProviderConfig, DriverConfig, GuardConfig,
    ProviderConfig, SessionDriverConfig, TokenDriverConfig,
};
#[cfg(feature = "session")]
pub use driver::SessionGuard;
pub use driver::{AuthTicket, BasicGuard, Guard, TokenGuard};
pub use error::{AuthError, AuthFuture};
pub use event::AuthEvent;
pub use extractor::{CurrentUser, GuardName, GuardUser};
pub use manager::{AuthManager, AuthManagerBuilder, GuardContext};
pub use provider::{Authenticatable, UserProvider};
pub use store::{CredentialStore, StoreFuture};

pub mod prelude {
    #[cfg(feature = "session")]
    pub use crate::SessionGuard;
    pub use crate::{
        Auth, AuthConfig, AuthError, AuthEvent, AuthFuture, AuthManager, AuthManagerBuilder,
        AuthTicket, Authenticatable, BasicDriverConfig, BasicGuard, CredentialStore, CurrentUser,
        DatabaseProviderConfig, DriverConfig, Guard, GuardConfig, GuardContext, GuardName,
        GuardUser, ProviderConfig, SessionDriverConfig, TokenDriverConfig, TokenGuard,
        UserProvider,
    };
}
