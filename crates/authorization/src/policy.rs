use std::{future::Future, pin::Pin};

use crate::Decision;

/// Future returned by `Policy::check`.
pub type PolicyFuture<'a> = Pin<Box<dyn Future<Output = Decision> + Send + 'a>>;

/// The rules for one kind of resource. `Gate::policy` registers it, and
/// `gate.allows_for(&user, "update", &post)` reaches it when no ability
/// defined with `Gate::define` for `Post` has that name.
///
/// ```ignore
/// struct PostPolicy;
///
/// impl Policy<User, Post> for PostPolicy {
///     fn check<'a>(&'a self, user: &'a User, action: &'a str, post: &'a Post) -> PolicyFuture<'a> {
///         Box::pin(async move {
///             match action {
///                 "view" => Decision::allow(),
///                 "update" | "delete" => (post.user_id == user.id).into(),
///                 _ => Decision::deny(),
///             }
///         })
///     }
/// }
/// ```
pub trait Policy<U, R>: Send + Sync + 'static {
    /// Decides whether `user` may do `action` to `resource`. Deny the
    /// actions the policy does not know.
    fn check<'a>(&'a self, user: &'a U, action: &'a str, resource: &'a R) -> PolicyFuture<'a>;
}
