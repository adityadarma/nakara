// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::{LocalDiskConfig, StorageFuture, StorageMetadata, WriteOptions};

struct Custom;
impl Storage for Custom {
    fn read<'a>(&'a self, _: &'a str) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn write<'a>(&'a self, _: &'a str, _: Vec<u8>, _: WriteOptions) -> StorageFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn delete<'a>(&'a self, _: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn exists<'a>(&'a self, _: &'a str) -> StorageFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }
    fn metadata<'a>(&'a self, _: &'a str) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async { Err(crate::StorageError::not_found("metadata")) })
    }
    fn list<'a>(&'a self, _: &'a str) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn copy<'a>(&'a self, _: &'a str, _: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn move_object<'a>(&'a self, _: &'a str, _: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn builds_named_local_and_custom_disks() {
    let config = StorageConfig::new("local")
        .disk("local", LocalDiskConfig::new())
        .disk("archive", LocalDiskConfig::new().root("storage/archive"))
        .disk("custom", StorageDiskConfig::Custom("memory_object".into()));
    let manager = StorageManager::builder(config)
        .extend(
            "memory_object",
            |_| Ok(Arc::new(Custom) as Arc<dyn Storage>),
        )
        .build(&Container::new())
        .unwrap();
    assert_eq!(manager.default_name(), "local");
    assert_eq!(manager.names(), ["archive", "custom", "local"]);
    assert_eq!(manager.kind("local"), Some("local"));
    assert_eq!(manager.kind("custom"), Some("memory_object"));
    assert!(manager.disk("archive").is_ok());
    assert!(matches!(
        manager.disk("missing"),
        Err(NamedResourceError::NotDefined { .. })
    ));
}

#[cfg(feature = "s3")]
#[test]
fn an_invalid_disk_that_is_not_the_default_is_unavailable_not_a_boot_failure() {
    use crate::S3DiskConfig;

    let config = StorageConfig::new("local")
        .disk("local", LocalDiskConfig::new())
        .disk("s3", S3DiskConfig::new(""));
    let manager = StorageManager::builder(config)
        .build(&Container::new())
        .unwrap();
    assert_eq!(manager.names(), ["local"]);
    assert_eq!(manager.kind("s3"), Some("s3"));
    assert!(manager.disk("local").is_ok());
    let error = match manager.disk("s3") {
        Err(NamedResourceError::Unavailable { name, reason, .. }) => (name, reason),
        _ => panic!("s3 disk should be unavailable"),
    };
    assert_eq!(error.0, "s3");
    assert!(error.1.contains("bucket"), "{}", error.1);
    assert!(matches!(
        manager.disk("missing"),
        Err(NamedResourceError::NotDefined { .. })
    ));
}

#[cfg(feature = "s3")]
#[test]
fn an_invalid_default_disk_fails_the_build() {
    use crate::S3DiskConfig;

    let config = StorageConfig::new("s3").disk("s3", S3DiskConfig::new(""));
    let error = StorageManager::builder(config)
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(
        error.contains("disk `s3`") && error.contains("bucket"),
        "{error}"
    );
}

#[test]
fn a_custom_disk_without_a_driver_is_unavailable_unless_it_is_the_default() {
    let config = StorageConfig::new("local")
        .disk("local", LocalDiskConfig::new())
        .disk("custom", StorageDiskConfig::Custom("memory_object".into()));
    let manager = StorageManager::builder(config)
        .build(&Container::new())
        .unwrap();
    assert!(matches!(
        manager.disk("custom"),
        Err(NamedResourceError::Unavailable { .. })
    ));
    let config = StorageConfig::new("custom")
        .disk("custom", StorageDiskConfig::Custom("memory_object".into()));
    assert!(
        StorageManager::builder(config)
            .build(&Container::new())
            .is_err()
    );
}
