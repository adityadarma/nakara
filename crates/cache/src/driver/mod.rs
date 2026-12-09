//! Built-in cache stores, one file each.

mod database;
mod file;
mod memory;
#[cfg(feature = "redis")]
mod redis;

#[cfg(feature = "redis")]
pub use self::redis::RedisCache;
pub use database::{CacheDatabase, CacheDatabaseService, CacheTarget, DatabaseCache, StoredEntry};
pub use file::FileCache;
pub use memory::MemoryCache;
