use std::sync::Arc;

use nakara_core::{FrameworkError, Module, RegisterContext, Result};

use crate::{MailConfig, MailManager, MailTransport, MailerContext, MailerFactory};

/// Binds `MailManager` and the default `Arc<dyn MailTransport>` in every mode.
#[derive(Default)]
pub struct MailModule {
    dependencies: &'static [&'static str],
    factories: Vec<(String, MailerFactory)>,
}

impl MailModule {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }
    pub fn extend<F>(mut self, kind: &str, factory: F) -> Self
    where
        F: Fn(&MailerContext<'_>) -> std::result::Result<Arc<dyn MailTransport>, String>
            + Send
            + Sync
            + 'static,
    {
        self.factories.push((kind.to_owned(), Arc::new(factory)));
        self
    }
}

impl Module for MailModule {
    fn name(&self) -> &'static str {
        "mail"
    }
    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }
    fn register(&self, context: &mut RegisterContext<'_>) -> Result<()> {
        let config = (*context.config::<MailConfig>()?).clone();
        let mut builder = MailManager::builder(config);
        for (kind, factory) in &self.factories {
            builder = builder.extend_arc(kind, factory.clone());
        }
        let manager = builder.build(context.container()).map_err(|_| {
            FrameworkError::Configuration("mail: invalid transport configuration".into())
        })?;
        context.bind(manager.default_mailer());
        context.bind(manager);
        Ok(())
    }
}
#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
