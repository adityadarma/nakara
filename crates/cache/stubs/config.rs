use nakara::cache::CacheConfig;
use nakara::core::env::{self, EnvError};

pub fn cache() -> Result<CacheConfig, EnvError> {
    Ok(CacheConfig {
        default: env::string("CACHE_STORE").default("{default}").into(),
        stores: [
{drivers}
        ]
        .into(),
    })
}
