use std::sync::{Arc, RwLock};

use nakara_core::{ScopedFuture, TaskScope};
use serde::Serialize;

use crate::{ViewError, ViewErrorKind, ViewManager};

static DEFAULT_MANAGER: RwLock<Option<Arc<ViewManager>>> = RwLock::new(None);

tokio::task_local! {
    static SCOPED_MANAGER: Arc<ViewManager>;
}

/// Static entry point to the default `ViewManager`, so a handler, job, or
/// command can render without injecting it, like `Db` for the database.
///
/// ```ignore
/// let page = View::render("emails.welcome", json!({ "name": "Ana" }))?;
/// ```
///
/// It uses the manager registered by `ViewProvider`. `nakara::view::render` is
/// the same call as a free function.
pub struct View;

impl View {
    /// The manager of the current task's container, else the one registered
    /// by the last booted `ViewProvider`.
    pub fn manager() -> Result<Arc<ViewManager>, ViewError> {
        if let Ok(manager) = SCOPED_MANAGER.try_with(Arc::clone) {
            return Ok(manager);
        }
        DEFAULT_MANAGER
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .ok_or_else(|| {
                ViewError::new(
                    ViewErrorKind::Unavailable,
                    "no view manager; boot ViewProvider first",
                )
            })
    }

    pub fn render<S: Serialize>(name: &str, context: S) -> Result<String, ViewError> {
        Self::manager()?.render(name, context)
    }

    /// False when the template is missing or no manager is booted.
    pub fn exists(name: &str) -> bool {
        Self::manager().is_ok_and(|manager| manager.exists(name))
    }

    #[cfg(feature = "http")]
    pub fn html<S: Serialize>(
        name: &str,
        context: S,
    ) -> Result<crate::Html, nakara_http::HttpError> {
        Self::manager()
            .and_then(|manager| manager.render(name, context))
            .map(crate::Html)
            .map_err(nakara_http::HttpError::internal)
    }
}

/// `View::render` as a free function: `nakara::view::render(..)`.
pub fn render<S: Serialize>(name: &str, context: S) -> Result<String, ViewError> {
    View::render(name, context)
}

pub(crate) fn set_default(manager: Arc<ViewManager>) {
    *DEFAULT_MANAGER
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(manager);
}

/// Makes `manager` the default of every task a runner wraps with
/// `Container::scoped`. `ViewProvider` registers it. Register it yourself when
/// you build a container by hand, for example in tests:
///
/// ```ignore
/// container.bind(TaskScopes::new().with(ViewScope::new(manager)));
/// ```
pub struct ViewScope(Arc<ViewManager>);

impl ViewScope {
    pub fn new(manager: Arc<ViewManager>) -> Self {
        Self(manager)
    }
}

impl TaskScope for ViewScope {
    fn enter<'a>(&'a self, work: ScopedFuture<'a>) -> ScopedFuture<'a> {
        Box::pin(SCOPED_MANAGER.scope(self.0.clone(), work))
    }
}

#[cfg(test)]
#[path = "../tests/unit/facade.rs"]
mod tests;
