use nakara::core::env::{self, EnvError};
use nakara::storage::StorageConfig;

/// Default named disk and each chosen disk's settings.
/// `STORAGE_DISK` picks the default.
pub fn storage() -> Result<StorageConfig, EnvError> {
    let config = StorageConfig::new(env::string("STORAGE_DISK").default("{default}"));
{drivers}
    Ok(config)
}
