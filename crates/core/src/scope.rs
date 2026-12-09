//! Task scopes: ambient, per-task state that a module installs once and that
//! every runner (HTTP requests, queue jobs, scheduled tasks, console
//! commands) applies around its work.
//!
//! The database module uses it to bind `Db` and `Model::query()` to the
//! `Database` of the container that runs the task. A module registers a scope
//! while it initializes; runners call [`Container::scoped`].

use std::{future::Future, pin::Pin, sync::Arc};

use crate::Container;

pub type ScopedFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

/// Wraps a unit of work. Implementations enter their ambient state (for
/// example a `tokio::task_local!` scope) around `work`.
pub trait TaskScope: Send + Sync + 'static {
    fn enter<'a>(&'a self, work: ScopedFuture<'a>) -> ScopedFuture<'a>;
}

/// Every scope registered in a container, outermost first. Bind the whole
/// list again after adding to it:
///
/// ```ignore
/// let scopes = ctx.get::<TaskScopes>().map(|s| (*s).clone()).unwrap_or_default();
/// bindings.bind(scopes.with(MyScope));
/// ```
#[derive(Clone, Default)]
pub struct TaskScopes(Vec<Arc<dyn TaskScope>>);

impl TaskScopes {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, scope: impl TaskScope) -> Self {
        self.0.push(Arc::new(scope));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn wrap<'a>(&'a self, work: ScopedFuture<'a>) -> ScopedFuture<'a> {
        self.0
            .iter()
            .rev()
            .fold(work, |work, scope| scope.enter(work))
    }
}

impl Container {
    /// Runs `future` inside every scope registered in this container. Without
    /// scopes it just awaits the future.
    ///
    /// Call it inside the task that does the work: ambient state such as a
    /// task-local does not carry across `tokio::spawn`.
    pub async fn scoped<T: Send>(&self, future: impl Future<Output = T> + Send) -> T {
        let Some(scopes) = self.get::<TaskScopes>().filter(|scopes| !scopes.is_empty()) else {
            return future.await;
        };
        let mut output = None;
        let slot = &mut output;
        scopes
            .wrap(Box::pin(async move {
                *slot = Some(future.await);
            }))
            .await;
        output.expect("a task scope must run the work it wraps")
    }
}

#[cfg(test)]
#[path = "../tests/unit/scope.rs"]
mod tests;
