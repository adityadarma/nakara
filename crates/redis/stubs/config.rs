use nakara::core::env::{self, EnvError};
use nakara::redis::{RedisConfig, RedisConnectionConfig};

pub fn redis() -> Result<RedisConfig, EnvError> {
    Ok(RedisConfig {
        default: "default".to_owned().into(),
        connections: [(
            "default".into(),
            RedisConnectionConfig {
                host: env::string("REDIS_HOST").into(),
                port: env::parse("REDIS_PORT").into(),
                username: env::string("REDIS_USERNAME").into(),
                password: env::string("REDIS_PASSWORD").into(),
                database: env::parse("REDIS_DB").into(),
                ..Default::default()
            },
        )]
        .into(),
    })
}
