use std::sync::Arc;

use nakara_core::{FrameworkError, Provider, RegisterContext, Result};

use crate::{DiskContext, DiskFactory, Storage, StorageConfig, StorageManager};

/// Binds `StorageManager` and the default `Arc<dyn Storage>`. Runs in every
/// execution mode, so HTTP handlers, workers, scheduler tasks, and console
/// commands can use the same named disks.
#[derive(Default)]
pub struct StorageProvider {
    dependencies: &'static [&'static str],
    factories: Vec<(String, DiskFactory)>,
}

impl StorageProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }

    pub fn extend<F>(mut self, kind: &str, factory: F) -> Self
    where
        F: Fn(&DiskContext<'_>) -> std::result::Result<Arc<dyn Storage>, String>
            + Send
            + Sync
            + 'static,
    {
        self.factories.push((kind.to_owned(), Arc::new(factory)));
        self
    }
}

impl Provider for StorageProvider {
    fn name(&self) -> &'static str {
        "storage"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn register(&self, context: &mut RegisterContext<'_>) -> Result<()> {
        let config = (*context.config::<StorageConfig>()?).clone();
        let mut builder = StorageManager::builder(config);
        for (kind, factory) in &self.factories {
            builder = builder.extend_arc(kind, factory.clone());
        }
        let manager = builder
            .build(context.container())
            .map_err(|error| FrameworkError::Configuration(format!("storage: {error}")))?;
        context.bind(manager.default_disk());
        context.bind(manager);
        Ok(())
    }
}
