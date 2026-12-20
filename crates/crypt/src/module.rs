use nakara_core::{ApplicationConfig, FrameworkError, Provider, RegisterContext, Result};

use crate::{Crypt, CryptConfig};

/// Binds `Crypt` for every application execution mode.
#[derive(Default)]
pub struct CryptProvider {
    dependencies: &'static [&'static str],
}

impl CryptProvider {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }
}

impl Provider for CryptProvider {
    fn name(&self) -> &'static str {
        "crypt"
    }
    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }
    fn register(&self, context: &mut RegisterContext<'_>) -> Result<()> {
        let config = context.config::<CryptConfig>()?;
        let application = context.config::<ApplicationConfig>()?;
        let crypt = Crypt::from_config(&config, application.app_key())
            .map_err(|_| FrameworkError::Configuration("crypt: invalid configuration".into()))?;
        context.bind(crypt);
        Ok(())
    }
}
#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
