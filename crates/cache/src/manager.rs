use std::{collections::HashMap, sync::Arc};

use nakara_core::{Application, Configuration, Container, NamedResourceError};

use crate::{Cache, CacheConfig, CacheStoreConfig, FileCache, MemoryCache};

/// Builds the store of a kind this crate does not provide.
pub type StoreFactory =
    Arc<dyn Fn(&StoreContext<'_>) -> Result<Arc<dyn Cache>, String> + Send + Sync>;

/// What a store factory receives: the store and the container, for example
/// to resolve a connection.
pub struct StoreContext<'a> {
    name: &'a str,
    config: &'a CacheStoreConfig,
    container: &'a Container,
}

impl<'a> StoreContext<'a> {
    /// Store name, a key of `CacheConfig::stores`.
    pub fn name(&self) -> &'a str {
        self.name
    }

    pub fn config(&self) -> &'a CacheStoreConfig {
        self.config
    }

    pub fn container(&self) -> &'a Container {
        self.container
    }

    /// Typed application config for a custom driver. Config loaders own all
    /// environment parsing; factories only construct services.
    pub fn app_config<T: Configuration>(&self) -> Result<Arc<T>, String> {
        let app = self
            .container
            .get::<Application>()
            .ok_or("Application is not bound; build custom drivers inside a provider lifecycle")?;
        app.config::<T>().map_err(|error| error.to_string())
    }
}

/// Every configured store. Built by
/// `CacheManager::builder(..).build(container)`; `CacheProvider` binds it.
pub struct CacheManager {
    default: String,
    stores: HashMap<String, Arc<dyn Cache>>,
    /// Store name to its kind (`array`, `file`, `redis`, or a custom kind).
    kinds: HashMap<String, String>,
}

impl CacheManager {
    /// The `array` and `file` kinds are built in, and `redis` with the
    /// `redis` feature; register others with `CacheManagerBuilder::extend`.
    pub fn builder(config: CacheConfig) -> CacheManagerBuilder {
        let builder = CacheManagerBuilder {
            config,
            factories: HashMap::new(),
            errors: Vec::new(),
        };
        #[cfg(feature = "redis")]
        let builder = builder.extend("redis", crate::RedisCache::factory);
        builder
    }

    pub fn default_name(&self) -> &str {
        &self.default
    }

    /// The default store.
    pub fn default_store(&self) -> Arc<dyn Cache> {
        self.stores[&self.default].clone()
    }

    /// Optional low-level lookup of store `name`.
    pub fn get(&self, name: &str) -> Option<Arc<dyn Cache>> {
        self.stores.get(name).cloned()
    }

    /// The kind of store `name`: `array`, `file`, `redis`, or the kind of a
    /// custom store.
    pub fn kind(&self, name: &str) -> Option<&str> {
        self.kinds.get(name).map(String::as_str)
    }

    /// Store `name` (`Cache::store('redis')`), or a typed unknown-name error.
    pub fn store(&self, name: &str) -> std::result::Result<Arc<dyn Cache>, NamedResourceError> {
        self.get(name)
            .ok_or_else(|| NamedResourceError::not_defined("cache store", name))
    }
}

/// Collects store factories, then builds the manager.
pub struct CacheManagerBuilder {
    config: CacheConfig,
    factories: HashMap<String, StoreFactory>,
    errors: Vec<String>,
}

const BUILT_IN: [&str; 3] = ["array", "database", "file"];

impl CacheManagerBuilder {
    /// Registers the store of kind `kind`: the kind of a
    /// `CacheStoreConfig::Custom` store, or `redis` when the `redis`
    /// feature is off. Registering a kind twice, or a built-in kind, fails
    /// in `build`.
    pub fn extend<F>(self, kind: &str, factory: F) -> Self
    where
        F: Fn(&StoreContext<'_>) -> Result<Arc<dyn Cache>, String> + Send + Sync + 'static,
    {
        self.extend_arc(kind, Arc::new(factory))
    }

    pub(crate) fn extend_arc(mut self, kind: &str, factory: StoreFactory) -> Self {
        if BUILT_IN.contains(&kind) {
            self.errors
                .push(format!("cache store kind `{kind}` is built in"));
        } else if self.factories.insert(kind.to_owned(), factory).is_some() {
            self.errors
                .push(format!("cache store kind `{kind}` registered twice"));
        }
        self
    }

    /// Validates the config and builds every store. Building does not
    /// connect: a Redis store connects on first use.
    pub fn build(self, container: &Container) -> Result<CacheManager, String> {
        if let Some(error) = self.errors.into_iter().next() {
            return Err(error);
        }
        self.config.validate()?;
        let mut stores = HashMap::new();
        let mut kinds = HashMap::new();
        for (name, config) in &self.config.stores {
            kinds.insert(name.clone(), config.kind().to_owned());
            let store: Arc<dyn Cache> = match config {
                CacheStoreConfig::Memory => Arc::new(MemoryCache::default()),
                CacheStoreConfig::File(file) => Arc::new(FileCache::new(file.directory()?)),
                CacheStoreConfig::Database(_) => {
                    let ctx = StoreContext {
                        name,
                        config,
                        container,
                    };
                    crate::DatabaseCache::factory(&ctx)
                        .map_err(|error| format!("store `{name}`: {error}"))?
                }
                CacheStoreConfig::Redis(_) | CacheStoreConfig::Custom(_) => {
                    let kind = config.kind();
                    let factory = self.factories.get(kind).ok_or_else(|| {
                        format!(
                            "store `{name}`: no store registered for kind `{kind}`; register one with CacheProvider::extend"
                        )
                    })?;
                    let ctx = StoreContext {
                        name,
                        config,
                        container,
                    };
                    factory(&ctx).map_err(|error| format!("store `{name}`: {error}"))?
                }
            };
            stores.insert(name.clone(), store);
        }
        Ok(CacheManager {
            default: self.config.default_name()?.to_owned(),
            stores,
            kinds,
        })
    }
}
#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;
