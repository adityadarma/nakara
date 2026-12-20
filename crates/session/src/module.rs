use std::sync::Arc;

use nakara_core::{
    ApplicationKey, ExecutionMode, FrameworkError, Provider, RegisterContext, Result,
};

use crate::{DriverContext, SessionConfig, SessionManager, SessionStore, StoreFactory};

/// Binds a `SessionManager` built from the application's `SessionConfig`.
/// HTTP only, so console commands and queue workers need no session settings.
/// List it before modules that use sessions (authentication), and apply the `start`
/// middleware to the router.
///
/// Custom drivers (stores the framework does not ship) need a factory:
///
/// ```ignore
/// SessionProvider::new()
///     .extend("dynamodb", |ctx| Ok(Arc::new(DynamoDbSessionStore::new(..)) as Arc<dyn SessionStore>))
/// ```
///
/// Only the factory of the driver in use runs, during `register`, with the
/// container as bound so far (for example a database connection bound by
/// the console kernel's bootstrap).
#[derive(Default)]
pub struct SessionProvider {
    dependencies: &'static [&'static str],
    factories: Vec<(String, StoreFactory)>,
}

impl SessionProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares application providers this configured module needs. Driver
    /// crates stay independent; the application names integrations such as
    /// `redis` or `database`, and command module selection follows them
    /// transitively.
    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }

    /// Registers the store of driver kind `kind` (see `SessionManagerBuilder::extend`).
    pub fn extend<F>(mut self, kind: &str, factory: F) -> Self
    where
        F: Fn(&DriverContext<'_>) -> std::result::Result<Arc<dyn SessionStore>, String>
            + Send
            + Sync
            + 'static,
    {
        self.factories.push((kind.to_owned(), Arc::new(factory)));
        self
    }
}

impl Provider for SessionProvider {
    fn name(&self) -> &'static str {
        "session"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn modes(&self) -> &'static [ExecutionMode] {
        &[ExecutionMode::Http]
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        let config = (*ctx.config::<SessionConfig>()?).clone();
        let application = ctx.config::<nakara_core::ApplicationConfig>().ok();
        let app_key = application
            .as_deref()
            .map(nakara_core::ApplicationConfig::app_key);
        let manager = build(config, &self.factories, ctx.container(), app_key)
            .map_err(|error| FrameworkError::Configuration(format!("session: {error}")))?;
        ctx.bind(manager);
        Ok(())
    }

    /// `session:prune`. It builds its own manager from the same factories,
    /// because this module binds the manager in HTTP mode only.
    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        crate::commands::session_commands(self.factories.clone())
    }
}

/// The `SessionManager` of `config` with the application's custom drivers.
pub(crate) fn build(
    config: SessionConfig,
    factories: &[(String, StoreFactory)],
    container: &nakara_core::Container,
    app_key: Option<&ApplicationKey>,
) -> std::result::Result<SessionManager, String> {
    let mut builder = SessionManager::builder(config);
    for (kind, factory) in factories {
        builder = builder.extend_arc(kind, factory.clone());
    }
    if let Some(app_key) = app_key {
        builder = builder.app_key(app_key.clone());
    }
    builder.build(container)
}
