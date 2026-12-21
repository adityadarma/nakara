use std::sync::Arc;

use nakara_core::{FrameworkError, Provider, RegisterContext, Result};

use crate::{Cache, CacheConfig, CacheManager, StoreContext, StoreFactory};

/// Binds a `CacheManager` built from the application's `CacheConfig`, and
/// its default store as `Arc<dyn Cache>`. Runs in every mode, so jobs and
/// commands can cache too. List it in `providers/mod.rs`, after `RedisProvider`
/// when a store uses Redis.
///
/// ```ignore
/// CacheProvider::new().extend("memcached", |ctx| Ok(Arc::new(MyMemcached::new(..)) as Arc<dyn Cache>))
/// ```
#[derive(Default)]
pub struct CacheProvider {
    dependencies: &'static [&'static str],
    factories: Vec<(String, StoreFactory)>,
}

impl CacheProvider {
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

    /// Registers the store of kind `kind` (see `CacheManagerBuilder::extend`).
    pub fn extend<F>(mut self, kind: &str, factory: F) -> Self
    where
        F: Fn(&StoreContext<'_>) -> std::result::Result<Arc<dyn Cache>, String>
            + Send
            + Sync
            + 'static,
    {
        self.factories.push((kind.to_owned(), Arc::new(factory)));
        self
    }
}

impl Provider for CacheProvider {
    fn name(&self) -> &'static str {
        "cache"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        let config = (*ctx.config::<CacheConfig>()?).clone();
        let mut builder = CacheManager::builder(config);
        for (kind, factory) in &self.factories {
            builder = builder.extend_arc(kind, factory.clone());
        }
        let manager = builder
            .build(ctx.container())
            .map_err(|error| FrameworkError::Configuration(format!("cache: {error}")))?;
        ctx.bind(manager.default_store());
        ctx.bind(manager);
        Ok(())
    }

    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        crate::commands::cache_commands()
    }
}
