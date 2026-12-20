//! Configurable cache stores:
//!
//! - `Cache`: the store contract (`get`, `set`, `delete`) plus `get_json`
//!   and `set_json`; `clear` and `prune` are optional capabilities that
//!   return `Unsupported` unless a store implements them;
//! - `CacheConfig` (`src/config/cache.rs`): the `default` store and named
//!   `stores`, each with its own settings;
//! - built-in stores `array` (in-process), `file`, `database` (SQL through
//!   `CacheDatabase`), and `redis` (feature `redis`, which
//!   depends on the `redis` library only); any other store implements
//!   `Cache` and is registered with `CacheProvider::extend`;
//! - `CacheProvider` binds a `CacheManager`, plus the default store as
//!   `Arc<dyn Cache>`, and provides `cache:clear` and `cache:prune`.
//!
//! Of the framework this crate depends only on `nakara-core`, so queue
//! workers and console applications can use it without HTTP.

pub mod commands;
mod config;
pub mod driver;
mod manager;
mod module;

use std::{future::Future, pin::Pin, time::Duration};

use anyhow::Result;
use serde::{Serialize, de::DeserializeOwned};

pub use config::{
    CacheConfig, CacheStoreConfig, DatabaseStoreConfig, FileStoreConfig, RedisStoreConfig,
};
#[cfg(feature = "redis")]
pub use driver::RedisCache;
pub use driver::{
    CacheDatabase, CacheDatabaseService, CacheTarget, DatabaseCache, FileCache, MemoryCache,
    StoredEntry,
};
pub use manager::{CacheManager, CacheManagerBuilder, StoreContext, StoreFactory};
pub use module::CacheProvider;

pub type CacheFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

/// A cache store. Values are bytes; use
/// `get_json` and `set_json` for typed values.
pub trait Cache: Send + Sync {
    /// `None` when missing or expired.
    fn get<'a>(&'a self, key: &'a str) -> CacheFuture<'a, Option<Vec<u8>>>;
    fn set<'a>(&'a self, key: &'a str, value: Vec<u8>, ttl: Duration) -> CacheFuture<'a, ()>;
    /// Deleting a missing key is not an error.
    fn delete<'a>(&'a self, key: &'a str) -> CacheFuture<'a, ()>;

    /// Removes every entry of this store, and nothing outside it (another
    /// prefix, database, or directory). Returns how many entries were
    /// removed. Stores that cannot do this safely keep the default, which
    /// fails with `Unsupported`.
    fn clear(&self) -> CacheFuture<'_, u64> {
        unsupported(Operation::Clear, "this store does not implement it")
    }

    /// Removes expired entries that are still stored. Returns how many were
    /// removed. Stores that expire entries themselves keep the default,
    /// which fails with `Unsupported`.
    fn prune(&self) -> CacheFuture<'_, u64> {
        unsupported(Operation::Prune, "this store does not implement it")
    }
}

/// An optional `Cache` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Clear,
    Prune,
}

impl std::fmt::Display for Operation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Clear => "clear",
            Self::Prune => "prune",
        })
    }
}

/// The error a store returns for an optional operation it does not
/// support. Find it with `error.downcast_ref::<Unsupported>()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub operation: Operation,
    /// Why, for the operator, for example "Redis removes expired keys itself".
    pub reason: &'static str,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is not supported: {}", self.operation, self.reason)
    }
}

impl std::error::Error for Unsupported {}

/// A future that fails with `Unsupported`, for `Cache` implementations.
pub fn unsupported<T: Send + 'static>(
    operation: Operation,
    reason: &'static str,
) -> CacheFuture<'static, T> {
    Box::pin(async move { Err(Unsupported { operation, reason }.into()) })
}

pub async fn get_json<T: DeserializeOwned>(
    cache: &(impl Cache + ?Sized),
    key: &str,
) -> Result<Option<T>> {
    cache
        .get(key)
        .await?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(Into::into))
        .transpose()
}

pub async fn set_json<T: Serialize>(
    cache: &(impl Cache + ?Sized),
    key: &str,
    value: &T,
    ttl: Duration,
) -> Result<()> {
    cache.set(key, serde_json::to_vec(value)?, ttl).await
}

pub mod prelude {
    pub use crate::{
        Cache, CacheConfig, CacheManager, CacheProvider, MemoryCache, Unsupported, get_json,
        set_json,
    };
}
