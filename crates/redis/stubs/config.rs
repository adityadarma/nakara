use nakara::core::env::{self, EnvError};
use nakara::redis::{RedisConfig, RedisConnectionConfig};

/// Named Redis connections: `default` for
/// queue and session, `cache` for the cache. Each reads `REDIS_<NAME>_*`.
pub fn redis() -> Result<RedisConfig, EnvError> {
    Ok(
        RedisConfig::new(env::string("REDIS_CONNECTION").default("default"))
            .connection(
                "default",
                RedisConnectionConfig::new()
                    .host(env::string("REDIS_DEFAULT_HOST"))
                    .port(env::parse("REDIS_DEFAULT_PORT"))
                    .username(env::string("REDIS_DEFAULT_USERNAME"))
                    .password(env::string("REDIS_DEFAULT_PASSWORD"))
                    .database(env::parse("REDIS_DEFAULT_DB").default(0)),
            )
            .connection(
                "cache",
                RedisConnectionConfig::new()
                    .host(env::string("REDIS_CACHE_HOST"))
                    .port(env::parse("REDIS_CACHE_PORT"))
                    .username(env::string("REDIS_CACHE_USERNAME"))
                    .password(env::string("REDIS_CACHE_PASSWORD"))
                    .database(env::parse("REDIS_CACHE_DB").default(1)),
            ),
    )
}
