use std::sync::Arc;

use minijinja::Environment;
use nakara_core::{FrameworkError, Provider, RegisterContext, Result, TaskScopes};

use crate::{ViewConfig, ViewConfigurator, ViewManager, ViewScope};

/// Binds `ViewManager` in every execution mode, so jobs and commands can render too.
#[derive(Default)]
pub struct ViewProvider {
    dependencies: &'static [&'static str],
    configurators: Vec<ViewConfigurator>,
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
        context.bind_arc(manager).bind(scopes);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
