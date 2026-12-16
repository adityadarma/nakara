use nakara::cache::CacheConfig;
use nakara::core::env::{self, EnvError};

/// Default store and each chosen store's settings.
/// `CACHE_STORE` picks the default.
pub fn cache() -> Result<CacheConfig, EnvError> {
    let config = CacheConfig::new(env::string("CACHE_STORE").default("{default}"));
{drivers}
    Ok(config)
}
