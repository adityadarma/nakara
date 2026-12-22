use nakara::core::env::{self, EnvError};
use nakara::storage::StorageConfig;

pub fn storage() -> Result<StorageConfig, EnvError> {
    Ok(StorageConfig {
        default: env::string("STORAGE_DISK").default("{default}").into(),
        disks: [
{drivers}
        ]
        .into(),
    })
}
