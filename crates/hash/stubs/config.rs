use nakara::core::env::{self, EnvError};
use nakara::hash::HashConfig;

/// Driver for new hashes and each chosen driver's cost settings. `HASH_DRIVER`
/// picks the driver. Hashes made by another driver still verify.
pub fn hash() -> Result<HashConfig, EnvError> {
    let config = HashConfig::new().default(env::string("HASH_DRIVER").default("{default}"));
{drivers}
    Ok(config)
}
