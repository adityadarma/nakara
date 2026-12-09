use nakara::cache::{CacheConfig, CacheStoreConfig, FileStoreConfig};
use nakara::core::env::{self, EnvError};

/// Default store and named stores.
/// `CACHE_STORE` picks the default.
pub fn cache() -> Result<CacheConfig, EnvError> {
    Ok(
        CacheConfig::new(env::string("CACHE_STORE").default("array"))
            .store("array", CacheStoreConfig::Memory)
            .store(
                "file",
                FileStoreConfig::new().path(env::string("CACHE_PATH")),
            ),
    )
}
