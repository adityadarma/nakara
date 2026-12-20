//! Role and permission checks. With the `authentication` feature it also has
//! the `abilities` and `ability` route middleware.

#[cfg(feature = "authentication")]
mod middleware;
#[cfg(feature = "authentication")]
pub use middleware::{abilities, ability};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Role(pub String);
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Permission(pub String);
pub trait Authorize {
    fn has_permission(&self, permission: &Permission) -> bool;
}

#[derive(Debug, Clone)]
pub struct Principal<I = i64> {
    pub user_id: I,
    pub role: Role,
}

impl<I> Authorize for Principal<I> {
    fn has_permission(&self, permission: &Permission) -> bool {
        match self.role.0.as_str() {
            "admin" => true,
            "user" => matches!(
                permission.0.as_str(),
                "todos:create"
                    | "todos:read"
                    | "todos:update-own"
                    | "todos:delete-own"
                    | "orders:read"
                    | "orders:create"
                    | "orders:pay"
            ),
            _ => false,
        }
    }
}

pub fn require(principal: &impl Authorize, permission: &str) -> bool {
    principal.has_permission(&Permission(permission.to_owned()))
}

pub fn owns<I: PartialEq>(principal: &Principal<I>, owner_id: I) -> bool {
    principal.role.0 == "admin" || principal.user_id == owner_id
}

pub mod prelude {
    pub use crate::{Authorize, Permission, Principal, Role, owns, require};
}
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
