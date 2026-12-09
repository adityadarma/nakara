use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::io::AsyncReadExt;

use anyhow::{Context, anyhow};
use sha2::{Digest, Sha256};

use crate::{Cache, CacheFuture};

/// One file per key (`FileStoreConfig`), named by the SHA-256 hash of the
/// key, holding `<expires_at_millis>\n<bytes>`. Written then renamed, so
/// readers never see a partial value. Expired files are deleted when read
/// or by `prune`. For one server, or servers sharing the directory.
///
/// `clear` and `prune` touch only files named like entries (64 hex digits)
/// and this store's temporary files, so other files in the directory and
/// other stores' directories are left alone.
pub struct FileCache {
    directory: PathBuf,
}

impl FileCache {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.directory
            .join(format!("{:x}", Sha256::digest(key.as_bytes())))
    }
}

/// Temporary files older than this were left by a writer that stopped
/// before renaming; `prune` removes them.
const ABANDONED: Duration = Duration::from_secs(600);

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A file this store wrote.
enum Owned {
    Entry,
    Temporary,
}

fn owned(name: &str) -> Option<Owned> {
    if is_hex(name, 64) {
        return Some(Owned::Entry);
    }
    let (entry, id) = name.split_once(".tmp-")?;
    (is_hex(entry, 64) && is_hex(id, 32)).then_some(Owned::Temporary)
}

/// Whether the entry at `path` has expired or cannot be read as an entry.
/// Reads only the expiry line.
async fn stale(path: &Path) -> io::Result<bool> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut header = Vec::with_capacity(40);
    (&mut file).take(40).read_to_end(&mut header).await?;
    let Some(split) = header.iter().position(|b| *b == b'\n') else {
        return Ok(true);
    };
    Ok(std::str::from_utf8(&header[..split])
        .ok()
        .and_then(|text| text.parse::<u128>().ok())
        .is_none_or(|expires| expires <= now_millis()))
}

/// Deletes `path`; a file already gone is not an error.
async fn remove(path: &Path) -> io::Result<bool> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

async fn write_atomic(directory: &Path, path: &Path, contents: Vec<u8>) -> io::Result<()> {
    tokio::fs::create_dir_all(directory).await?;
    let temporary = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let written = match tokio::fs::write(&temporary, contents).await {
        Ok(()) => tokio::fs::rename(&temporary, path).await,
        Err(error) => Err(error),
    };
    if written.is_err() {
        let _ = tokio::fs::remove_file(&temporary).await;
    }
    written
}

impl FileCache {
    /// This store's files: their path and kind.
    async fn owned_files(&self) -> io::Result<Vec<(PathBuf, Owned)>> {
        let mut entries = match tokio::fs::read_dir(&self.directory).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut files = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            if !entry.file_type().await?.is_file() {
                continue;
            }
            if let Some(kind) = entry.file_name().to_str().and_then(owned) {
                files.push((entry.path(), kind));
            }
        }
        Ok(files)
    }
}

impl Cache for FileCache {
    fn get<'a>(&'a self, key: &'a str) -> CacheFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            let path = self.path(key);
            let contents = match tokio::fs::read(&path).await {
                Ok(contents) => contents,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error).context("file cache"),
            };
            let split = contents
                .iter()
                .position(|b| *b == b'\n')
                .ok_or_else(|| anyhow!("file cache: corrupt entry"))?;
            let expires: u128 = std::str::from_utf8(&contents[..split])?
                .parse()
                .map_err(|_| anyhow!("file cache: corrupt entry"))?;
            if expires <= now_millis() {
                let _ = tokio::fs::remove_file(&path).await;
                return Ok(None);
            }
            Ok(Some(contents[split + 1..].to_vec()))
        })
    }

    fn set<'a>(&'a self, key: &'a str, value: Vec<u8>, ttl: Duration) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let mut contents = format!("{}\n", now_millis() + ttl.as_millis()).into_bytes();
            contents.extend_from_slice(&value);
            write_atomic(&self.directory, &self.path(key), contents)
                .await
                .context("file cache")
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            match tokio::fs::remove_file(self.path(key)).await {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    Err(error).context("file cache")
                }
                _ => Ok(()),
            }
        })
    }

    /// Deletes every entry and temporary file of this store. The directory
    /// itself and files the store did not write stay.
    fn clear(&self) -> CacheFuture<'_, u64> {
        Box::pin(async move {
            let mut removed = 0;
            for (path, kind) in self.owned_files().await.context("file cache")? {
                if remove(&path).await.context("file cache")? && matches!(kind, Owned::Entry) {
                    removed += 1;
                }
            }
            Ok(removed)
        })
    }

    /// Deletes expired and unreadable entries, and temporary files that a
    /// stopped writer left behind.
    fn prune(&self) -> CacheFuture<'_, u64> {
        Box::pin(async move {
            let mut removed = 0;
            for (path, kind) in self.owned_files().await.context("file cache")? {
                let expired = match kind {
                    Owned::Entry => match stale(&path).await {
                        Ok(stale) => stale,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                        Err(error) => return Err(error).context("file cache"),
                    },
                    Owned::Temporary => tokio::fs::metadata(&path)
                        .await
                        .and_then(|metadata| metadata.modified())
                        .ok()
                        .and_then(|modified| modified.elapsed().ok())
                        .is_some_and(|age| age >= ABANDONED),
                };
                if expired
                    && remove(&path).await.context("file cache")?
                    && matches!(kind, Owned::Entry)
                {
                    removed += 1;
                }
            }
            Ok(removed)
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/file.rs"]
mod tests;
