//! Helpers shared by driver tests.

use std::io;

/// Yields `remaining` bytes of a repeating pattern, then fails if `fail`.
pub struct PatternReader {
    pub remaining: usize,
    pub fail: bool,
    pub offset: usize,
}

impl PatternReader {
    pub fn new(remaining: usize) -> Self {
        Self {
            remaining,
            fail: false,
            offset: 0,
        }
    }

    pub fn failing(remaining: usize) -> Self {
        Self {
            fail: true,
            ..Self::new(remaining)
        }
    }
}

pub fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|index| (index % 251) as u8).collect()
}

impl tokio::io::AsyncRead for PatternReader {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        if self.remaining == 0 {
            return std::task::Poll::Ready(if self.fail {
                Err(io::Error::other("source exploded at /secret/path"))
            } else {
                Ok(())
            });
        }
        let count = self.remaining.min(buf.remaining()).min(10_000);
        for _ in 0..count {
            buf.put_slice(&[(self.offset % 251) as u8]);
            self.offset += 1;
        }
        self.remaining -= count;
        std::task::Poll::Ready(Ok(()))
    }
}

use std::{collections::BTreeMap, sync::Mutex};

use crate::{
    Storage, StorageError, StorageErrorKind, StorageFuture, StorageMetadata, WriteOptions, path,
};

/// A custom driver that implements only the required methods, so tests
/// exercise every default implementation of the trait.
#[derive(Default)]
pub struct MemoryStorage {
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Storage for MemoryStorage {
    fn read<'a>(&'a self, object: &'a str) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            self.objects
                .lock()
                .unwrap()
                .get(&object)
                .cloned()
                .ok_or_else(|| StorageError::not_found("read"))
        })
    }

    fn write<'a>(
        &'a self,
        object: &'a str,
        contents: Vec<u8>,
        _: WriteOptions,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            self.objects.lock().unwrap().insert(object, contents);
            Ok(())
        })
    }

    fn delete<'a>(&'a self, object: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            self.objects.lock().unwrap().remove(&object);
            Ok(())
        })
    }

    fn exists<'a>(&'a self, object: &'a str) -> StorageFuture<'a, bool> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            Ok(self.objects.lock().unwrap().contains_key(&object))
        })
    }

    fn metadata<'a>(&'a self, object: &'a str) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let size = self
                .objects
                .lock()
                .unwrap()
                .get(&object)
                .map(Vec::len)
                .ok_or_else(|| StorageError::not_found("metadata"))?;
            Ok(StorageMetadata {
                path: object,
                size: size as u64,
                modified: Some(std::time::SystemTime::now()),
                ..StorageMetadata::default()
            })
        })
    }

    fn list<'a>(&'a self, prefix: &'a str) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async move {
            let prefix = path::prefix(prefix)?;
            Ok(self
                .objects
                .lock()
                .unwrap()
                .iter()
                .filter(|(key, _)| {
                    prefix.is_empty() || **key == prefix || path::child(&prefix, key).is_some()
                })
                .map(|(key, value)| StorageMetadata {
                    path: key.clone(),
                    size: value.len() as u64,
                    ..StorageMetadata::default()
                })
                .collect())
        })
    }

    fn copy<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let contents = self.read(from).await?;
            self.write(to, contents, WriteOptions::new()).await
        })
    }

    fn move_object<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            self.copy(from, to).await?;
            self.delete(from).await
        })
    }
}

/// Directory and convenience behaviour every driver must share. Expects an
/// empty disk and leaves it empty.
pub async fn directory_contract(disk: &dyn Storage) {
    for (object, contents) in [
        ("root.txt", "r"),
        ("docs/a.txt", "aa"),
        ("docs/b.pdf", "bbb"),
        ("docs/sub/c.txt", "c"),
        ("docs/sub/deep/d.txt", "d"),
        ("docs-archive/f.txt", "f"),
        ("other/e.txt", "e"),
    ] {
        disk.write(object, contents.as_bytes().to_vec(), WriteOptions::new())
            .await
            .unwrap();
    }
    assert_eq!(disk.files("").await.unwrap(), ["root.txt"]);
    assert_eq!(
        disk.files("docs/").await.unwrap(),
        ["docs/a.txt", "docs/b.pdf"]
    );
    assert_eq!(
        disk.all_files("docs").await.unwrap(),
        [
            "docs/a.txt",
            "docs/b.pdf",
            "docs/sub/c.txt",
            "docs/sub/deep/d.txt"
        ]
    );
    assert_eq!(
        disk.directories("").await.unwrap(),
        ["docs", "docs-archive", "other"]
    );
    assert_eq!(disk.directories("docs").await.unwrap(), ["docs/sub"]);
    assert_eq!(
        disk.all_directories("docs").await.unwrap(),
        ["docs/sub", "docs/sub/deep"]
    );
    assert!(disk.files("missing").await.unwrap().is_empty());
    assert!(disk.directories("missing").await.unwrap().is_empty());
    assert_eq!(
        disk.files("../x").await.unwrap_err().kind(),
        StorageErrorKind::InvalidPath
    );

    match disk.make_directory("empty/inner").await {
        Ok(()) => {
            assert!(
                disk.directories("")
                    .await
                    .unwrap()
                    .contains(&"empty".to_owned())
            );
            assert_eq!(disk.directories("empty").await.unwrap(), ["empty/inner"]);
            let all = disk.all_directories("").await.unwrap();
            assert!(all.contains(&"empty/inner".to_owned()), "{all:?}");
            assert!(disk.files("empty").await.unwrap().is_empty());
            disk.delete_directory("empty").await.unwrap();
            assert!(
                !disk
                    .directories("")
                    .await
                    .unwrap()
                    .contains(&"empty".to_owned())
            );
        }
        Err(error) => assert_eq!(error.kind(), StorageErrorKind::Unsupported),
    }
    assert_eq!(
        disk.make_directory("").await.unwrap_err().kind(),
        StorageErrorKind::InvalidPath
    );

    assert!(disk.missing("nope.txt").await.unwrap());
    assert!(!disk.missing("root.txt").await.unwrap());
    assert_eq!(disk.size("docs/b.pdf").await.unwrap(), 3);
    assert!(disk.last_modified("docs/b.pdf").await.unwrap().is_some());
    assert_eq!(
        disk.mime_type("docs/b.pdf").await.unwrap().as_deref(),
        Some("application/pdf")
    );
    assert_eq!(
        disk.size("nope.txt").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );

    disk.append("logs/app.log", b"a".to_vec()).await.unwrap();
    disk.append("logs/app.log", b"b".to_vec()).await.unwrap();
    disk.prepend("logs/app.log", b"0".to_vec()).await.unwrap();
    assert_eq!(disk.read("logs/app.log").await.unwrap(), b"0ab");

    assert_eq!(
        disk.delete_many(&["docs/a.txt", "../x"])
            .await
            .unwrap_err()
            .kind(),
        StorageErrorKind::InvalidPath
    );
    assert!(
        disk.exists("docs/a.txt").await.unwrap(),
        "validated before deleting"
    );
    disk.delete_many(&["docs/a.txt", "docs/b.pdf", "never-existed.txt"])
        .await
        .unwrap();
    assert!(disk.files("docs").await.unwrap().is_empty());

    assert_eq!(
        disk.delete_directory("").await.unwrap_err().kind(),
        StorageErrorKind::InvalidPath
    );
    disk.delete_directory("docs").await.unwrap();
    disk.delete_directory("missing").await.unwrap();
    assert!(disk.all_files("docs").await.unwrap().is_empty());
    assert_eq!(
        disk.all_files("docs-archive").await.unwrap(),
        ["docs-archive/f.txt"],
        "sibling with the same name prefix survives"
    );
    assert_eq!(
        disk.directories("").await.unwrap(),
        ["docs-archive", "logs", "other"]
    );

    for directory in ["docs-archive", "logs", "other"] {
        disk.delete_directory(directory).await.unwrap();
    }
    disk.delete("root.txt").await.unwrap();
    assert!(disk.all_files("").await.unwrap().is_empty());
    assert!(disk.all_directories("").await.unwrap().is_empty());
}

#[tokio::test]
async fn trait_defaults_work_for_custom_drivers() {
    use tokio::io::AsyncReadExt;
    let disk = MemoryStorage::default();
    directory_contract(&disk).await;

    disk.write_stream(
        "s.bin",
        Box::pin(PatternReader::new(70_000)),
        WriteOptions::new(),
    )
    .await
    .unwrap();
    let mut found = Vec::new();
    disk.read_stream("s.bin")
        .await
        .unwrap()
        .read_to_end(&mut found)
        .await
        .unwrap();
    assert_eq!(found, pattern(70_000));
    for kind in [
        disk.url("s.bin").await.unwrap_err().kind(),
        disk.visibility("s.bin").await.unwrap_err().kind(),
        disk.temporary_url(
            "s.bin",
            std::time::Duration::from_secs(60),
            crate::TemporaryUrlOptions::new(),
        )
        .await
        .unwrap_err()
        .kind(),
    ] {
        assert_eq!(kind, StorageErrorKind::Unsupported);
    }
}
