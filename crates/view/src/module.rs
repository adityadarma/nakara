use std::sync::Arc;

use minijinja::Environment;
use nakara_core::{FrameworkError, Provider, RegisterContext, Result, TaskScopes};

#[cfg(feature = "http")]
use crate::views::ViewComposers;
#[cfg(feature = "http")]
use crate::{ComposerFuture, ViewComposer};
use crate::{ViewConfig, ViewConfigurator, ViewManager, ViewScope};
#[cfg(feature = "http")]
use nakara_core::Container;
#[cfg(feature = "authentication")]
use nakara_http::contract::FromRequestParts;
#[cfg(feature = "http")]
use nakara_http::contract::RequestParts;

/// Binds `ViewManager` in every execution mode, so jobs and commands can render too.
#[derive(Default)]
pub struct ViewProvider {
    dependencies: &'static [&'static str],
    configurators: Vec<ViewConfigurator>,
    #[cfg(feature = "http")]
    composers: Vec<ViewComposer>,
}

impl ViewProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }

    /// Registers filters, functions, or globals, for example
    /// `.configure(|env| env.add_global("app_name", "Nakara"))`.
    pub fn configure<F>(mut self, configure: F) -> Self
    where
        F: Fn(&mut Environment<'static>) + Send + Sync + 'static,
    {
        self.configurators.push(Arc::new(configure));
        self
    }

    /// Adds data to every page rendered through `Views`, such as the current
    /// user or the CSRF token. `composer` runs once per request, before the
    /// handler, with the request and the container, and returns a JSON object.
    /// Data a handler passes to `Views::response` wins over a shared key.
    ///
    /// ```ignore
    /// fn shared<'a>(parts: &'a mut RequestParts, container: &'a Container) -> ComposerFuture<'a> {
    ///     Box::pin(async move {
    ///         let session = Session::from_request_parts(parts, container).await?;
    ///         Ok(json!({ "csrf": session.token() }))
    ///     })
    /// }
    ///
    /// ViewProvider::new().share(shared)
    /// ```
    ///
    /// `View::render` and `ViewManager::render` have no request and do not
    /// receive shared data.
    #[cfg(feature = "http")]
    pub fn share<F>(mut self, composer: F) -> Self
    where
        F: for<'a> Fn(&'a mut RequestParts, &'a Container) -> ComposerFuture<'a>
            + Send
            + Sync
            + 'static,
    {
        self.composers.push(Arc::new(composer));
        self
    }
}

#[cfg(feature = "authentication")]
impl ViewProvider {
    /// Adds `auth.user` to every page: the authenticated user of the default
    /// guard as the object `project` builds, or `null` for a guest.
    /// `project` picks the fields a template may see, so a password hash or a
    /// secret never reaches a page by accident.
    ///
    /// ```ignore
    /// ViewProvider::new().share_user::<User, _>(|user| {
    ///     json!({ "id": user.id, "name": user.name, "is_admin": user.is_admin })
    /// })
    /// ```
    ///
    /// In a template: `{% if auth.user %}{{ auth.user.name }}{% endif %}`.
    /// The request needs the `AuthManager<U>` binding and, for the session
    /// guard, the session middleware.
    pub fn share_user<U, F>(self, project: F) -> Self
    where
        U: nakara_authentication::Authenticatable,
        F: Fn(&U) -> serde_json::Value + Send + Sync + 'static,
    {
        self.share_auth::<U, F>(None, "user".to_owned(), project)
    }

    /// Like `share_user`, for the user of another guard, under `auth.<key>`.
    /// An application with two user types calls it once per type, and the
    /// keys sit side by side in `auth`:
    ///
    /// ```ignore
    /// ViewProvider::new()
    ///     .share_user::<User, _>(|user| json!({ "name": user.name }))
    ///     .share_user_for::<Admin, _>("admin", "admin", |admin| json!({ "name": admin.name }))
    /// ```
    ///
    /// In a template: `{{ auth.user.name }}` and `{{ auth.admin.name }}`.
    /// `guard` is a key of `AuthConfig::guards` that belongs to the user type
    /// `U`. A guard that is not one of `U`'s fails the request.
    pub fn share_user_for<U, F>(self, guard: &str, key: &str, project: F) -> Self
    where
        U: nakara_authentication::Authenticatable,
        F: Fn(&U) -> serde_json::Value + Send + Sync + 'static,
    {
        self.share_auth::<U, F>(Some(guard.to_owned()), key.to_owned(), project)
    }

    fn share_auth<U, F>(self, guard: Option<String>, key: String, project: F) -> Self
    where
        U: nakara_authentication::Authenticatable,
        F: Fn(&U) -> serde_json::Value + Send + Sync + 'static,
    {
        let project = Arc::new(project);
        self.share(move |parts, container| {
            let project = project.clone();
            let guard = guard.clone();
            let key = key.clone();
            Box::pin(async move {
                let mut auth =
                    nakara_authentication::Auth::<U>::from_request_parts(parts, container).await?;
                if let Some(guard) = &guard {
                    auth = auth.use_guard(guard)?;
                }
                let user = auth.user().await?;
                Ok(serde_json::json!({
                    "auth": { key: user.as_ref().map(|user| project(user)) },
                }))
            })
        })
    }
}

impl Provider for ViewProvider {
    fn name(&self) -> &'static str {
        "view"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn register(&self, context: &mut RegisterContext<'_>) -> Result<()> {
        let config = (*context.config::<ViewConfig>()?).clone();
        let mut builder = ViewManager::builder(config);
        for configurator in &self.configurators {
            builder = builder.configure_arc(configurator.clone());
        }
        let manager = builder
            .build()
            .map_err(|_| FrameworkError::Configuration("view: invalid configuration".into()))?;
        let manager = Arc::new(manager);
        let scopes = context
            .get::<TaskScopes>()
            .map(|scopes| (*scopes).clone())
            .unwrap_or_default()
            .with(ViewScope::new(manager.clone()));
        crate::facade::set_default(manager.clone());
        #[cfg(feature = "http")]
        {
            context.bind(ViewComposers(self.composers.clone()));
            // `views/errors/<status>.html` replaces the built-in error page
            // of that status. The page gets `status` and `message`.
            let pages = manager.clone();
            context.bind(nakara_http::ErrorTemplates::new(move |status, message| {
                let name = format!("errors.{}", status.as_u16());
                if !pages.exists(&name) {
                    return None;
                }
                pages
                    .render(
                        &name,
                        serde_json::json!({ "status": status.as_u16(), "message": message }),
                    )
                    .ok()
            }));
        }
        context.bind_arc(manager).bind(scopes);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
