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
