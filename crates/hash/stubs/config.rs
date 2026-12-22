use nakara::core::env::{self, EnvError};
use nakara::hash::HashConfig;

pub fn hash() -> Result<HashConfig, EnvError> {
    Ok(HashConfig {
        default: env::string("HASH_DRIVER").default("{default}").into(),
        drivers: [
{drivers}
        ]
        .into(),
    })
}
