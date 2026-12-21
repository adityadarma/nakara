mod memory;
#[cfg(feature = "redis")]
mod redis;

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use nakara_core::{Application, Configuration, Container};

use crate::ScheduleStoreConfig;

pub use memory::MemoryScheduleStore;
#[cfg(feature = "redis")]
pub use redis::RedisScheduleStore;

pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send + 'a>>;

/// Atomic scheduler coordination. An occurrence claim is retained until its
/// TTL; an overlap lease is renewable/releasable only by its owner token.
pub trait ScheduleStore: Send + Sync {
    /// Whether separate OS processes coordinate through this store.
    fn distributed(&self) -> bool;

    fn claim_occurrence<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool>;

    fn acquire_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool>;

    fn renew_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool>;

    fn release_lease<'a>(&'a self, key: &'a str, owner: &'a str) -> StoreFuture<'a, bool>;
}

pub type StoreFactory =
    Arc<dyn Fn(&ScheduleStoreContext<'_>) -> Result<Arc<dyn ScheduleStore>, String> + Send + Sync>;

/// Settings/container supplied to a custom store factory.
pub struct ScheduleStoreContext<'a> {
    name: &'a str,
    config: &'a ScheduleStoreConfig,
    container: &'a Container,
}

impl<'a> ScheduleStoreContext<'a> {
    pub(crate) fn new(
        name: &'a str,
        config: &'a ScheduleStoreConfig,
        container: &'a Container,
    ) -> Self {
        Self {
            name,
            config,
            container,
        }
    }

    pub fn name(&self) -> &'a str {
        self.name
    }

    pub fn config(&self) -> &'a ScheduleStoreConfig {
        self.config
    }

    pub fn container(&self) -> &'a Container {
        self.container
    }

    pub fn app_config<T: Configuration>(&self) -> Result<Arc<T>, String> {
        let app = self
            .container
            .get::<Application>()
            .ok_or("Application is not bound; build schedule stores inside a provider lifecycle")?;
        app.config::<T>().map_err(|error| error.to_string())
    }
}

/// One held overlap lease. Release is explicit; on process death the store
/// TTL is the fallback.
pub(crate) struct Lease {
    pub(crate) store: Arc<dyn ScheduleStore>,
    pub(crate) key: String,
    pub(crate) owner: String,
    pub(crate) ttl: Duration,
}

impl Lease {
    pub fn new(store: Arc<dyn ScheduleStore>, key: String, owner: String, ttl: Duration) -> Self {
        Self {
            store,
            key,
            owner,
            ttl,
        }
    }

    pub async fn release(self) -> anyhow::Result<bool> {
        self.store.release_lease(&self.key, &self.owner).await
    }
}
