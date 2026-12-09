use std::{
    io,
    path::{Path, PathBuf},
};

use tokio::sync::Mutex;

use crate::{
    LocalDiskConfig, Storage, StorageError, StorageErrorKind, StorageFuture, StorageMetadata,
    StorageReader, Visibility, WriteOptions, options, path,
};

/// Filesystem disk rooted at one directory. Existing symlinks in every
/// object path are rejected and recursive listing never follows them.
/// Operations on one instance are serialized; atomic rename also protects
/// readers using another instance of the same root from partial writes.
///
/// Visibility maps to Unix permissions like Flysystem: public files are
/// `0644`, private files `0600`.
pub struct LocalStorage {
    root: PathBuf,
    url: Option<String>,
    visibility: Option<Visibility>,
    operations: Mutex<()>,
}

impl LocalStorage {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            url: None,
            visibility: None,
            operations: Mutex::new(()),
        }
    }

    pub fn from_config(config: &LocalDiskConfig) -> Result<Self, String> {
        let mut storage = Self::new(config.root_path()?);
        storage.url = config.base_url()?.map(str::to_owned);
        storage.visibility = config.default_visibility()?;
        Ok(storage)
    }

    /// Public base URL used by `url()`.
    pub fn with_url(mut self, url: impl Into<String>) -> Result<Self, String> {
        let url = url.into();
        path::validate_base_url(&url, true)?;
        self.url = Some(url);
        Ok(self)
    }

    /// Default visibility for writes that do not set one.
    pub fn with_visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = Some(visibility);
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    async fn canonical_root(&self, operation: &'static str) -> Result<PathBuf, StorageError> {
        tokio::fs::create_dir_all(&self.root)
            .await
            .map_err(|error| io_error(operation, error))?;
        let metadata = tokio::fs::symlink_metadata(&self.root)
            .await
            .map_err(|error| io_error(operation, error))?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(StorageError::new(
                operation,
                StorageErrorKind::InvalidPath,
                "local root must be a real directory, not a symlink",
            ));
        }
        tokio::fs::canonicalize(&self.root)
            .await
            .map_err(|error| io_error(operation, error))
    }

    async fn destination(
        &self,
        normalized: &str,
        operation: &'static str,
    ) -> Result<PathBuf, StorageError> {
        let root = self.canonical_root(operation).await?;
        let parts: Vec<&str> = normalized.split('/').collect();
        let mut current = root;
        for part in &parts[..parts.len() - 1] {
            current.push(part);
            match tokio::fs::symlink_metadata(&current).await {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(StorageError::new(
                        operation,
                        StorageErrorKind::InvalidPath,
                        "object path contains a symlink",
                    ));
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(StorageError::new(
                        operation,
                        StorageErrorKind::InvalidPath,
                        "object parent is not a directory",
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    tokio::fs::create_dir(&current)
                        .await
                        .map_err(|error| io_error(operation, error))?;
                }
                Err(error) => return Err(io_error(operation, error)),
            }
        }
        let path = current.join(parts[parts.len() - 1]);
        match tokio::fs::symlink_metadata(&path).await {
            Ok(metadata) if metadata.file_type().is_symlink() => Err(StorageError::new(
                operation,
                StorageErrorKind::InvalidPath,
                "object path is a symlink",
            )),
            Ok(metadata) if metadata.is_dir() => Err(StorageError::new(
                operation,
                StorageErrorKind::InvalidPath,
                "object path is a directory",
            )),
            Ok(_) => Ok(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path),
            Err(error) => Err(io_error(operation, error)),
        }
    }

    async fn existing(
        &self,
        normalized: &str,
        operation: &'static str,
    ) -> Result<PathBuf, StorageError> {
        let root = self.canonical_root(operation).await?;
        let mut current = root;
        for part in normalized.split('/') {
            current.push(part);
            let metadata = match tokio::fs::symlink_metadata(&current).await {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(StorageError::not_found(operation));
                }
                Err(error) => return Err(io_error(operation, error)),
            };
            if metadata.file_type().is_symlink() {
                return Err(StorageError::new(
                    operation,
                    StorageErrorKind::InvalidPath,
                    "object path contains a symlink",
                ));
            }
        }
        let metadata = tokio::fs::metadata(&current)
            .await
            .map_err(|error| io_error(operation, error))?;
        if !metadata.is_file() {
            return Err(StorageError::new(
                operation,
                StorageErrorKind::InvalidPath,
                "object path is not a file",
            ));
        }
        Ok(current)
    }

    async fn write_atomic(
        &self,
        normalized: &str,
        contents: &[u8],
        visibility: Option<Visibility>,
        operation: &'static str,
    ) -> Result<(), StorageError> {
        let destination = self.destination(normalized, operation).await?;
        let parent = destination
            .parent()
            .expect("object destination has a parent");
        let temporary = parent.join(format!(".nakara-tmp-{}", uuid::Uuid::new_v4().simple()));
        let result = async {
            let mut options = tokio::fs::OpenOptions::new();
            options.write(true).create_new(true);
            let mut file = options
                .open(&temporary)
                .await
                .map_err(|error| io_error(operation, error))?;
            use tokio::io::AsyncWriteExt;
            file.write_all(contents)
                .await
                .map_err(|error| io_error(operation, error))?;
            apply_mode(&temporary, &destination, visibility, operation).await?;
            file.sync_all()
                .await
                .map_err(|error| io_error(operation, error))?;
            tokio::fs::rename(&temporary, &destination)
                .await
                .map_err(|error| io_error(operation, error))
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&temporary).await;
        }
        result
    }

    /// Walks `normalized` below the root without following symlinks.
    /// `Ok(None)` when it does not exist; an error if it is not a directory.
    async fn existing_directory(
        &self,
        normalized: &str,
        operation: &'static str,
    ) -> Result<Option<PathBuf>, StorageError> {
        let mut current = self.canonical_root(operation).await?;
        if normalized.is_empty() {
            return Ok(Some(current));
        }
        for part in normalized.split('/') {
            current.push(part);
            match tokio::fs::symlink_metadata(&current).await {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(StorageError::new(
                        operation,
                        StorageErrorKind::InvalidPath,
                        "directory path contains a symlink",
                    ));
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(StorageError::new(
                        operation,
                        StorageErrorKind::InvalidPath,
                        "path is not a directory",
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(io_error(operation, error)),
            }
        }
        Ok(Some(current))
    }

    /// Direct children of a directory: (files, directories), sorted,
    /// skipping symlinks and temporary files.
    async fn children(
        &self,
        normalized: &str,
        operation: &'static str,
    ) -> Result<(Vec<String>, Vec<String>), StorageError> {
        let Some(directory) = self.existing_directory(normalized, operation).await? else {
            return Ok((Vec::new(), Vec::new()));
        };
        let mut files = Vec::new();
        let mut directories = Vec::new();
        let mut entries = tokio::fs::read_dir(&directory)
            .await
            .map_err(|error| io_error(operation, error))?;
        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|error| io_error(operation, error))?
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry
                .file_type()
                .await
                .map_err(|error| io_error(operation, error))?;
            let relative = if normalized.is_empty() {
                name.clone()
            } else {
                format!("{normalized}/{name}")
            };
            if kind.is_dir() {
                directories.push(relative);
            } else if kind.is_file() && !name.starts_with(".nakara-tmp-") {
                files.push(relative);
            }
        }
        files.sort();
        directories.sort();
        Ok((files, directories))
    }

    /// Streams into a temporary file without holding the instance lock,
    /// then re-validates the destination and renames under the lock.
    async fn write_streamed(
        &self,
        normalized: &str,
        mut contents: StorageReader,
        visibility: Option<Visibility>,
    ) -> Result<(), StorageError> {
        const OPERATION: &str = "write_stream";
        let (destination, temporary, mut file) = {
            let _guard = self.operations.lock().await;
            let destination = self.destination(normalized, OPERATION).await?;
            let parent = destination
                .parent()
                .expect("object destination has a parent");
            let temporary = parent.join(format!(".nakara-tmp-{}", uuid::Uuid::new_v4().simple()));
            let file = tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .await
                .map_err(|error| io_error(OPERATION, error))?;
            (destination, temporary, file)
        };
        let result = async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let read = contents
                    .read(&mut buffer)
                    .await
                    .map_err(|_| StorageError::source_failed(OPERATION))?;
                if read == 0 {
                    break;
                }
                file.write_all(&buffer[..read])
                    .await
                    .map_err(|error| io_error(OPERATION, error))?;
            }
            apply_mode(&temporary, &destination, visibility, OPERATION).await?;
            file.sync_all()
                .await
                .map_err(|error| io_error(OPERATION, error))?;
            drop(file);
            let _guard = self.operations.lock().await;
            if self.destination(normalized, OPERATION).await? != destination {
                return Err(StorageError::new(
                    OPERATION,
                    StorageErrorKind::InvalidPath,
                    "object destination changed during the write",
                ));
            }
            tokio::fs::rename(&temporary, &destination)
                .await
                .map_err(|error| io_error(OPERATION, error))
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&temporary).await;
        }
        result
    }

    /// Append/prepend under the instance lock, replacing atomically.
    async fn combine(
        &self,
        object: &str,
        contents: Vec<u8>,
        prepend: bool,
    ) -> Result<(), StorageError> {
        let operation = if prepend { "prepend" } else { "append" };
        let object = path::object_path(object)?;
        let _guard = self.operations.lock().await;
        let existing = match self.existing(&object, operation).await {
            Ok(file) => tokio::fs::read(file)
                .await
                .map_err(|error| io_error(operation, error))?,
            Err(error) if error.kind() == StorageErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let combined = if prepend {
            [contents, existing].concat()
        } else {
            [existing, contents].concat()
        };
        self.write_atomic(&object, &combined, self.visibility, operation)
            .await
    }

    async fn metadata_for(
        &self,
        path: String,
        file: &Path,
        operation: &'static str,
    ) -> Result<StorageMetadata, StorageError> {
        let metadata = tokio::fs::metadata(file)
            .await
            .map_err(|error| io_error(operation, error))?;
        Ok(StorageMetadata {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            content_type: options::guess_content_type(&path),
            path,
            ..StorageMetadata::default()
        })
    }
}

impl Storage for LocalStorage {
    fn read<'a>(&'a self, object: &'a str) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let _guard = self.operations.lock().await;
            let file = self.existing(&object, "read").await?;
            tokio::fs::read(file)
                .await
                .map_err(|error| io_error("read", error))
        })
    }

    fn write<'a>(
        &'a self,
        object: &'a str,
        contents: Vec<u8>,
        options: WriteOptions,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            options.validate("write")?;
            let visibility = options.visibility.or(self.visibility);
            let _guard = self.operations.lock().await;
            self.write_atomic(&object, &contents, visibility, "write")
                .await
        })
    }

    fn read_stream<'a>(&'a self, object: &'a str) -> StorageFuture<'a, StorageReader> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let _guard = self.operations.lock().await;
            let file = self.existing(&object, "read_stream").await?;
            // The open handle keeps reading the same file even if an atomic
            // write replaces the path afterwards.
            let file = tokio::fs::File::open(file)
                .await
                .map_err(|error| io_error("read_stream", error))?;
            Ok(Box::pin(file) as StorageReader)
        })
    }

    fn write_stream<'a>(
        &'a self,
        object: &'a str,
        contents: StorageReader,
        options: WriteOptions,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            options.validate("write_stream")?;
            self.write_streamed(&object, contents, options.visibility.or(self.visibility))
                .await
        })
    }

    fn delete<'a>(&'a self, object: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let _guard = self.operations.lock().await;
            match self.existing(&object, "delete").await {
                Ok(file) => tokio::fs::remove_file(file)
                    .await
                    .map_err(|error| io_error("delete", error)),
                Err(error) if error.kind() == StorageErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            }
        })
    }

    fn exists<'a>(&'a self, object: &'a str) -> StorageFuture<'a, bool> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let _guard = self.operations.lock().await;
            match self.existing(&object, "exists").await {
                Ok(_) => Ok(true),
                Err(error) if error.kind() == StorageErrorKind::NotFound => Ok(false),
                Err(error) => Err(error),
            }
        })
    }

    fn metadata<'a>(&'a self, object: &'a str) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let _guard = self.operations.lock().await;
            let file = self.existing(&object, "metadata").await?;
            self.metadata_for(object, &file, "metadata").await
        })
    }

    fn list<'a>(&'a self, requested: &'a str) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async move {
            let requested = path::prefix(requested)?;
            let _guard = self.operations.lock().await;
            let root = self.canonical_root("list").await?;
            let start = if requested.is_empty() {
                root.clone()
            } else {
                let mut current = root.clone();
                for part in requested.split('/') {
                    current.push(part);
                    match tokio::fs::symlink_metadata(&current).await {
                        Ok(metadata) if metadata.file_type().is_symlink() => {
                            return Err(StorageError::new(
                                "list",
                                StorageErrorKind::InvalidPath,
                                "list prefix contains a symlink",
                            ));
                        }
                        Ok(_) => {}
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            return Ok(Vec::new());
                        }
                        Err(error) => return Err(io_error("list", error)),
                    }
                }
                current
            };
            if tokio::fs::metadata(&start)
                .await
                .map_err(|error| io_error("list", error))?
                .is_file()
            {
                return Ok(vec![self.metadata_for(requested, &start, "list").await?]);
            }

            let mut pending = vec![start];
            let mut files = Vec::new();
            while let Some(directory) = pending.pop() {
                let mut entries = tokio::fs::read_dir(&directory)
                    .await
                    .map_err(|error| io_error("list", error))?;
                while let Some(entry) = entries
                    .next_entry()
                    .await
                    .map_err(|error| io_error("list", error))?
                {
                    let kind = entry
                        .file_type()
                        .await
                        .map_err(|error| io_error("list", error))?;
                    if kind.is_symlink() {
                        continue;
                    }
                    if kind.is_dir() {
                        pending.push(entry.path());
                    } else if kind.is_file()
                        && !entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with(".nakara-tmp-")
                    {
                        let relative = entry
                            .path()
                            .strip_prefix(&root)
                            .expect("listed path stays under root")
                            .components()
                            .map(|component| component.as_os_str().to_string_lossy())
                            .collect::<Vec<_>>()
                            .join("/");
                        files.push(self.metadata_for(relative, &entry.path(), "list").await?);
                    }
                }
            }
            files.sort_by(|left, right| left.path.cmp(&right.path));
            Ok(files)
        })
    }

    fn copy<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let from = path::object_path(from)?;
            let to = path::object_path(to)?;
            let _guard = self.operations.lock().await;
            let source = self.existing(&from, "copy").await?;
            let contents = tokio::fs::read(source)
                .await
                .map_err(|error| io_error("copy", error))?;
            self.write_atomic(&to, &contents, self.visibility, "copy")
                .await
        })
    }

    fn move_object<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let from = path::object_path(from)?;
            let to = path::object_path(to)?;
            let _guard = self.operations.lock().await;
            let source = self.existing(&from, "move").await?;
            let destination = self.destination(&to, "move").await?;
            tokio::fs::rename(source, destination)
                .await
                .map_err(|error| io_error("move", error))
        })
    }

    fn files<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            let _guard = self.operations.lock().await;
            Ok(self.children(&directory, "files").await?.0)
        })
    }

    fn directories<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            let _guard = self.operations.lock().await;
            Ok(self.children(&directory, "directories").await?.1)
        })
    }

    fn all_directories<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            let _guard = self.operations.lock().await;
            let mut pending = vec![directory];
            let mut found = Vec::new();
            while let Some(current) = pending.pop() {
                let (_, children) = self.children(&current, "all_directories").await?;
                pending.extend(children.iter().cloned());
                found.extend(children);
            }
            found.sort();
            Ok(found)
        })
    }

    fn make_directory<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let directory = path::directory("make_directory", directory)?;
            let _guard = self.operations.lock().await;
            let mut current = self.canonical_root("make_directory").await?;
            for part in directory.split('/') {
                current.push(part);
                match tokio::fs::symlink_metadata(&current).await {
                    Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                        return Err(StorageError::new(
                            "make_directory",
                            StorageErrorKind::InvalidPath,
                            "path contains a symlink or a file",
                        ));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        tokio::fs::create_dir(&current)
                            .await
                            .map_err(|error| io_error("make_directory", error))?;
                    }
                    Err(error) => return Err(io_error("make_directory", error)),
                }
            }
            Ok(())
        })
    }

    fn delete_directory<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let directory = path::directory("delete_directory", directory)?;
            let _guard = self.operations.lock().await;
            match self
                .existing_directory(&directory, "delete_directory")
                .await?
            {
                // remove_dir_all removes symlinks inside without following them.
                Some(path) => tokio::fs::remove_dir_all(path)
                    .await
                    .map_err(|error| io_error("delete_directory", error)),
                None => Ok(()),
            }
        })
    }

    fn append<'a>(&'a self, object: &'a str, contents: Vec<u8>) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.combine(object, contents, false).await })
    }

    fn prepend<'a>(&'a self, object: &'a str, contents: Vec<u8>) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.combine(object, contents, true).await })
    }

    fn url<'a>(&'a self, object: &'a str) -> StorageFuture<'a, String> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let base = self.url.as_deref().ok_or_else(|| {
                StorageError::unsupported("url", "configure a `url` for this local disk")
            })?;
            Ok(path::join_url(base, &object))
        })
    }

    fn visibility<'a>(&'a self, object: &'a str) -> StorageFuture<'a, Visibility> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let _guard = self.operations.lock().await;
            let file = self.existing(&object, "visibility").await?;
            mode_visibility(&file).await
        })
    }

    fn set_visibility<'a>(
        &'a self,
        object: &'a str,
        visibility: Visibility,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let _guard = self.operations.lock().await;
            let file = self.existing(&object, "set_visibility").await?;
            set_mode(&file, visibility, "set_visibility").await
        })
    }
}

/// Explicit visibility wins; otherwise a replaced file keeps its
/// permissions, so overwriting a private file never makes it public.
async fn apply_mode(
    temporary: &Path,
    destination: &Path,
    visibility: Option<Visibility>,
    operation: &'static str,
) -> Result<(), StorageError> {
    if let Some(visibility) = visibility {
        return set_mode(temporary, visibility, operation).await;
    }
    match tokio::fs::symlink_metadata(destination).await {
        Ok(existing) if existing.is_file() => {
            tokio::fs::set_permissions(temporary, existing.permissions())
                .await
                .map_err(|error| io_error(operation, error))
        }
        _ => Ok(()),
    }
}

#[cfg(unix)]
async fn set_mode(
    file: &Path,
    visibility: Visibility,
    operation: &'static str,
) -> Result<(), StorageError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = match visibility {
        Visibility::Public => 0o644,
        Visibility::Private => 0o600,
    };
    tokio::fs::set_permissions(file, std::fs::Permissions::from_mode(mode))
        .await
        .map_err(|error| io_error(operation, error))
}

#[cfg(not(unix))]
async fn set_mode(_: &Path, _: Visibility, operation: &'static str) -> Result<(), StorageError> {
    Err(StorageError::unsupported(
        operation,
        "local visibility needs Unix permissions",
    ))
}

#[cfg(unix)]
async fn mode_visibility(file: &Path) -> Result<Visibility, StorageError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = tokio::fs::metadata(file)
        .await
        .map_err(|error| io_error("visibility", error))?
        .permissions()
        .mode();
    Ok(if mode & 0o044 != 0 {
        Visibility::Public
    } else {
        Visibility::Private
    })
}

#[cfg(not(unix))]
async fn mode_visibility(_: &Path) -> Result<Visibility, StorageError> {
    Err(StorageError::unsupported(
        "visibility",
        "local visibility needs Unix permissions",
    ))
}

fn io_error(operation: &'static str, error: io::Error) -> StorageError {
    match error.kind() {
        io::ErrorKind::NotFound => StorageError::not_found(operation),
        io::ErrorKind::AlreadyExists => StorageError::new(
            operation,
            StorageErrorKind::AlreadyExists,
            "object already exists",
        ),
        _ => StorageError::backend(operation),
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/local.rs"]
mod tests;
