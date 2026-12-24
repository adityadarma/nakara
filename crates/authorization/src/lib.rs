//! Authorization for authenticated users: a `Gate` with abilities defined by
//! the application, per-resource `Policy` types, and `before` hooks. With
//! the `authentication` feature it also has the `Authz` extractor, the `can`
//! route middleware, and the `abilities` and `ability` middleware that check
//! the scope of an access token.

mod decision;
mod gate;
mod policy;

#[cfg(feature = "authentication")]
mod authz;
#[cfg(feature = "authentication")]
mod middleware;

#[cfg(feature = "authentication")]
pub use authz::Authz;
pub use decision::{DEFAULT_DENIAL, Decision, Denied};
pub use gate::{Ability, Gate, IntoAbility, NoResource, OnResource};
#[cfg(feature = "authentication")]
pub use middleware::{abilities, ability, can};
pub use policy::{Policy, PolicyFuture};

pub mod prelude {
    pub use crate::{Decision, Denied, Gate, Policy, PolicyFuture};
}
