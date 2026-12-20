//! Named local and S3-compatible storage disks.
//!
//! Of the framework this crate depends only on `nakara-core`. `local` is
//! always available; `s3` uses the external AWS SDK behind feature `s3`.

mod config;
pub mod driver;
mod error;
mod manager;
mod module;
mod options;
mod path;
#[cfg(test)]
#[path = "../tests/unit/test_support.rs"]
mod test_support;

use std::{collections::BTreeMap, future::Future, pin::Pin, time::Duration, time::SystemTime};

#[cfg(feature = "s3")]
pub use config::S3DiskConfig;
pub use config::{LocalDiskConfig, StorageConfig, StorageDiskConfig};
pub use driver::LocalStorage;
#[cfg(feature = "s3")]
pub use driver::S3Storage;
pub use error::{StorageError, StorageErrorKind};
pub use manager::{DiskContext, DiskFactory, StorageManager, StorageManagerBuilder};
pub use module::StorageProvider;
pub use options::{
    MAX_TEMPORARY_URL_LIFETIME, TemporaryUploadUrl, TemporaryUrlOptions, Visibility, WriteOptions,
};

pub type StorageFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StorageError>> + Send + 'a>>;

/// Streaming object contents.
/// Wrap any `AsyncRead` with `Box::pin(reader)`.
pub type StorageReader = Pin<Box<dyn tokio::io::AsyncRead + Send + 'static>>;

/// Safe metadata for one object. Custom drivers can build it with
/// `StorageMetadata { path, size, ..Default::default() }`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageMetadata {
    pub path: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub etag: Option<String>,
    /// Stored type on S3; guessed from the extension on `local`.
    pub content_type: Option<String>,
    pub cache_control: Option<String>,
    pub content_disposition: Option<String>,
    /// User metadata (`x-amz-meta-*`); always empty on `local`.
    pub metadata: BTreeMap<String, String>,
}

/// Async object storage contract. Paths are normalized relative object
/// names using `/`; absolute paths, `.`/`..`, empty segments, backslashes,
/// controls, and paths over 1024 bytes are rejected by every built-in
/// driver.
pub trait Storage: Send + Sync {
    fn read<'a>(&'a self, path: &'a str) -> StorageFuture<'a, Vec<u8>>;

    fn write<'a>(
        &'a self,
        path: &'a str,
        contents: Vec<u8>,
        options: WriteOptions,
    ) -> StorageFuture<'a, ()>;

    /// Opens the object for streaming reads without loading it into
    /// memory. The default implementation buffers `read`.
    fn read_stream<'a>(&'a self, path: &'a str) -> StorageFuture<'a, StorageReader> {
        Box::pin(async move {
            let contents = self.read(path).await?;
            Ok(Box::pin(std::io::Cursor::new(contents)) as StorageReader)
        })
    }

    /// Writes everything `contents` yields. Built-in drivers keep memory
    /// bounded (local streams to a temporary file, S3 uses multipart
    /// upload); the default implementation buffers into `write`.
    fn write_stream<'a>(
        &'a self,
        path: &'a str,
        contents: StorageReader,
        options: WriteOptions,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let mut contents = contents;
            let mut buffer = Vec::new();
            tokio::io::AsyncReadExt::read_to_end(&mut contents, &mut buffer)
                .await
                .map_err(|_| StorageError::source_failed("write_stream"))?;
            self.write(path, buffer, options).await
        })
    }

    /// Missing objects are not an error.
    fn delete<'a>(&'a self, path: &'a str) -> StorageFuture<'a, ()>;

    fn exists<'a>(&'a self, path: &'a str) -> StorageFuture<'a, bool>;

    fn metadata<'a>(&'a self, path: &'a str) -> StorageFuture<'a, StorageMetadata>;

    /// Recursive list under `prefix`; an empty prefix lists the disk.
    fn list<'a>(&'a self, prefix: &'a str) -> StorageFuture<'a, Vec<StorageMetadata>>;

    fn copy<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()>;

    fn move_object<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()>;

    /// Public URL of an object. The object is
    /// not checked for existence. Uses the disk's `url` when configured.
    fn url<'a>(&'a self, path: &'a str) -> StorageFuture<'a, String> {
        let _ = path;
        unsupported("url")
    }

    /// Signed download URL valid for `expires` (1 second to 7 days).
    fn temporary_url<'a>(
        &'a self,
        path: &'a str,
        expires: Duration,
        options: TemporaryUrlOptions,
    ) -> StorageFuture<'a, String> {
        let _ = (path, expires, options);
        unsupported("temporary_url")
    }

    /// Signed upload request valid for `expires`.
    fn temporary_upload_url<'a>(
        &'a self,
        path: &'a str,
        expires: Duration,
        options: WriteOptions,
    ) -> StorageFuture<'a, TemporaryUploadUrl> {
        let _ = (path, expires, options);
        unsupported("temporary_upload_url")
    }

    fn visibility<'a>(&'a self, path: &'a str) -> StorageFuture<'a, Visibility> {
        let _ = path;
        unsupported("visibility")
    }

    // ---- Directories (`files`, `all_files`, `directories`, ...).
    // Paths are returned relative to the disk, sorted. An empty
    // `directory` means the disk root.

    /// Files directly inside `directory`.
    fn files<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            let files = self.all_files(&directory).await?;
            Ok(files
                .into_iter()
                .filter(|file| {
                    path::child(&directory, file).is_some_and(|rest| !rest.contains('/'))
                })
                .collect())
        })
    }

    /// Files inside `directory` and all of its subdirectories.
    fn all_files<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            Ok(self
                .list(&directory)
                .await?
                .into_iter()
                .map(|entry| entry.path)
                .filter(|file| path::child(&directory, file).is_some())
                .collect())
        })
    }

    /// Directories directly inside `directory`. The default derives them
    /// from file paths, so empty directories are not reported.
    fn directories<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            let all = self.all_directories(&directory).await?;
            Ok(all
                .into_iter()
                .filter(|dir| path::child(&directory, dir).is_some_and(|rest| !rest.contains('/')))
                .collect())
        })
    }

    fn all_directories<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            let files = self.all_files(&directory).await?;
            Ok(path::ancestors_under(
                &directory,
                files.iter().map(String::as_str),
            ))
        })
    }

    /// Creates `directory`. Object stores write a `directory/` marker.
    fn make_directory<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            path::directory("make_directory", directory)?;
            Err(StorageError::unsupported(
                "make_directory",
                "this storage driver does not support it",
            ))
        })
    }

    /// Deletes `directory` and everything in it. The disk root is refused;
    /// a missing directory is not an error.
    fn delete_directory<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let directory = path::directory("delete_directory", directory)?;
            for file in self.all_files(&directory).await? {
                self.delete(&file).await?;
            }
            Ok(())
        })
    }

    // ---- Convenience methods.

    /// Deletes several objects; every path is validated before any delete.
    fn delete_many<'a>(&'a self, paths: &'a [&'a str]) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let paths = paths
                .iter()
                .map(|value| path::object_path(value))
                .collect::<Result<Vec<_>, _>>()?;
            for object in paths {
                self.delete(&object).await?;
            }
            Ok(())
        })
    }

    /// Appends `contents`, creating the object when missing. Not atomic
    /// across processes; S3 rewrites the whole object.
    fn append<'a>(&'a self, path: &'a str, contents: Vec<u8>) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let mut existing = read_or_empty(self, path).await?;
            existing.extend_from_slice(&contents);
            self.write(path, existing, WriteOptions::new()).await
        })
    }

    /// Prepends `contents`, creating the object when missing.
    fn prepend<'a>(&'a self, path: &'a str, contents: Vec<u8>) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let existing = read_or_empty(self, path).await?;
            let mut combined = contents;
            combined.extend_from_slice(&existing);
            self.write(path, combined, WriteOptions::new()).await
        })
    }

    fn missing<'a>(&'a self, path: &'a str) -> StorageFuture<'a, bool> {
        Box::pin(async move { Ok(!self.exists(path).await?) })
    }

    fn size<'a>(&'a self, path: &'a str) -> StorageFuture<'a, u64> {
        Box::pin(async move { Ok(self.metadata(path).await?.size) })
    }

    fn last_modified<'a>(&'a self, path: &'a str) -> StorageFuture<'a, Option<SystemTime>> {
        Box::pin(async move { Ok(self.metadata(path).await?.modified) })
    }

    /// Stored content type, or a guess from the extension.
    fn mime_type<'a>(&'a self, path: &'a str) -> StorageFuture<'a, Option<String>> {
        Box::pin(async move {
            let metadata = self.metadata(path).await?;
            Ok(metadata
                .content_type
                .or_else(|| options::guess_content_type(&metadata.path)))
        })
    }

    fn set_visibility<'a>(
        &'a self,
        path: &'a str,
        visibility: Visibility,
    ) -> StorageFuture<'a, ()> {
        let _ = (path, visibility);
        unsupported("set_visibility")
    }
}

async fn read_or_empty<S: Storage + ?Sized>(
    storage: &S,
    path: &str,
) -> Result<Vec<u8>, StorageError> {
    match storage.read(path).await {
        Err(error) if error.kind() == StorageErrorKind::NotFound => Ok(Vec::new()),
        other => other,
    }
}

fn unsupported<'a, T: Send + 'a>(operation: &'static str) -> StorageFuture<'a, T> {
    Box::pin(async move {
        Err(StorageError::unsupported(
            operation,
            "this storage driver does not support it",
        ))
    })
}

pub mod prelude {
    pub use crate::{
        Storage, StorageConfig, StorageManager, StorageMetadata, StorageProvider, StorageReader,
        TemporaryUrlOptions, Visibility, WriteOptions,
    };
}
