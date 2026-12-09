use nakara::core::env::{self, EnvError};
use nakara::storage::{LocalDiskConfig, StorageConfig};

/// Default named disk and local root.
pub fn storage() -> Result<StorageConfig, EnvError> {
    Ok(
        StorageConfig::new(env::string("STORAGE_DISK").default("local")).disk(
            "local",
            LocalDiskConfig::new()
                .root(env::string("STORAGE_LOCAL_ROOT"))
                .url(env::string("STORAGE_LOCAL_URL")),
        ),
    )
}