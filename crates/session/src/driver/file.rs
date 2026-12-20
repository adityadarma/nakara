use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{PRUNE_BATCH, SessionFuture, SessionStore, StoredSession, now};
use crate::SessionError;

/// `SessionStore` on the local file system (`FileDriverConfig`): one
/// file per session at `<directory>/<key>`, readable only by the process
/// owner on Unix. Expired files are deleted when read; files of sessions
/// that are never read again are removed by `prune` (`session:prune`).
pub struct FileStore {
    directory: PathBuf,
    fsync: bool,
}

impl FileStore {
    /// Flushes every write to disk; see `with_fsync`.
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            fsync: true,
        }
    }

    /// `false` skips the flush after each write (`FileDriverConfig::fsync`).
    pub fn with_fsync(mut self, fsync: bool) -> Self {
        self.fsync = fsync;
        self
    }

    /// Accepts only a SHA-256 hex digest, so a key never points outside
    /// the directory.
    fn path(&self, key: &str) -> Result<PathBuf, SessionError> {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("file store: invalid session key".into());
        }
        Ok(self.directory.join(key))
    }
}

/// Temporary files older than this were left by a writer or a prune that
/// stopped half-way; `prune` removes or restores them.
const ABANDONED: Duration = Duration::from_secs(600);

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A file this store wrote, by its name.
enum Owned {
    /// `<key>`: a session.
    Session,
    /// `<key>.tmp-<id>`: a write that has not been renamed yet.
    Writing,
    /// `<key>.gc-<id>`: a session `prune` set aside.
    Pruning(String),
}

fn owned(name: &str) -> Option<Owned> {
    if is_hex(name, 64) {
        return Some(Owned::Session);
    }
    let (key, rest) = name.split_once('.')?;
    if !is_hex(key, 64) {
        return None;
    }
    if rest.strip_prefix("tmp-").is_some_and(|id| is_hex(id, 32)) {
        return Some(Owned::Writing);
    }
    rest.strip_prefix("gc-")
        .filter(|id| is_hex(id, 32))
        .map(|_| Owned::Pruning(key.to_owned()))
}

/// Whether the session file at `path` expired at or before `before`, or is
/// not a session file. Reads only the expiry line. `None` when the file is
/// gone.
async fn stale(path: &Path, before: i64) -> io::Result<Option<bool>> {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut header = Vec::with_capacity(24);
    (&mut file).take(24).read_to_end(&mut header).await?;
    let expires_at = header
        .iter()
        .position(|b| *b == b'\n')
        .and_then(|end| std::str::from_utf8(&header[..end]).ok())
        .and_then(|text| text.parse::<i64>().ok());
    Ok(Some(
        expires_at.is_none_or(|expires_at| expires_at <= before),
    ))
}

async fn age(path: &Path) -> Option<Duration> {
    tokio::fs::metadata(path)
        .await
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()
}

/// Deletes `path`; a file already gone is not an error.
async fn remove(path: &Path) -> io::Result<bool> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Puts the set-aside file `aside` back at `path` unless a newer session
/// file is there, then removes `aside`. `hard_link` fails when `path`
/// exists, so a newer write is never replaced.
async fn restore(aside: &Path, path: &Path) -> io::Result<()> {
    match tokio::fs::hard_link(aside, path).await {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        // File systems without hard links.
        Err(_) if !tokio::fs::try_exists(path).await? => {
            return tokio::fs::rename(aside, path).await;
        }
        Err(_) => {}
    }
    remove(aside).await.map(|_| ())
}

fn failure(error: io::Error) -> SessionError {
    SessionError::new(format!("file store: {error}"))
}

async fn create_private_dir(directory: &Path) -> io::Result<()> {
    let mut builder = tokio::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(directory).await
}

async fn write_private(path: &Path, contents: &[u8], fsync: bool) -> io::Result<()> {
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).await?;
    file.write_all(contents).await?;
    if fsync {
        file.sync_all().await?;
    }
    Ok(())
}

impl FileStore {
    /// Sets the expired session `path` aside with an atomic rename, then
    /// checks the file that was moved: when a request replaced the session
    /// between the first check and the rename, it is live and goes back.
    /// Returns whether an expired session was removed.
    async fn prune_session(&self, path: &Path, key: &str, before: i64) -> io::Result<bool> {
        if stale(path, before).await? != Some(true) {
            return Ok(false);
        }
        let aside = self
            .directory
            .join(format!("{key}.gc-{}", uuid::Uuid::new_v4().simple()));
        match tokio::fs::rename(path, &aside).await {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        }
        if stale(&aside, before).await? == Some(false) {
            restore(&aside, path).await?;
            return Ok(false);
        }
        remove(&aside).await
    }
}

impl SessionStore for FileStore {
    fn read<'a>(&'a self, key: &'a str) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async move {
            let path = self.path(key)?;
            let contents = match tokio::fs::read_to_string(&path).await {
                Ok(contents) => contents,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(failure(error)),
            };
            // `<expires_at>\n<payload>`
            let (expires_at, payload) = contents
                .split_once('\n')
                .and_then(|(expires, payload)| Some((expires.parse::<i64>().ok()?, payload)))
                .ok_or("file store: corrupt session file")?;
            if expires_at <= now() {
                let _ = tokio::fs::remove_file(&path).await;
                return Ok(None);
            }
            Ok(Some(StoredSession {
                payload: payload.to_owned(),
                expires_at,
            }))
        })
    }

    fn write<'a>(
        &'a self,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()> {
        Box::pin(async move {
            let path = self.path(key)?;
            create_private_dir(&self.directory).await.map_err(failure)?;
            let contents = format!("{expires_at}\n{payload}");
            // Write then rename, so readers never see a partial file.
            let temporary = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
            let written = match write_private(&temporary, contents.as_bytes(), self.fsync).await {
                Ok(()) => tokio::fs::rename(&temporary, &path).await,
                Err(error) => Err(error),
            };
            if let Err(error) = written {
                let _ = tokio::fs::remove_file(&temporary).await;
                return Err(failure(error));
            }
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, key: &'a str) -> SessionFuture<'a, ()> {
        Box::pin(async move {
            match tokio::fs::remove_file(self.path(key)?).await {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failure(error)),
                _ => Ok(()),
            }
        })
    }

    /// Streams the directory, so memory stays bounded however many files it
    /// holds, and pauses every `PRUNE_BATCH` files. Removes expired and
    /// unreadable session files, and temporary files abandoned for ten
    /// minutes; files the store did not write are left alone.
    fn prune(&self, before: i64) -> SessionFuture<'_, u64> {
        Box::pin(async move {
            let mut entries = match tokio::fs::read_dir(&self.directory).await {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
                Err(error) => return Err(failure(error)),
            };
            let mut removed = 0;
            let mut seen = 0;
            while let Some(entry) = entries.next_entry().await.map_err(failure)? {
                seen += 1;
                if seen % PRUNE_BATCH == 0 {
                    tokio::task::yield_now().await;
                }
                let Some(kind) = entry.file_name().to_str().and_then(owned) else {
                    continue;
                };
                let path = entry.path();
                let done = match kind {
                    Owned::Session => {
                        let key = entry.file_name().to_string_lossy().into_owned();
                        self.prune_session(&path, &key, before).await
                    }
                    Owned::Writing if age(&path).await.is_some_and(|age| age >= ABANDONED) => {
                        remove(&path).await.map(|_| false)
                    }
                    Owned::Pruning(key) if age(&path).await.is_some_and(|age| age >= ABANDONED) => {
                        match stale(&path, before).await {
                            Ok(Some(false)) => restore(&path, &self.directory.join(key))
                                .await
                                .map(|_| false),
                            Ok(_) => remove(&path).await,
                            Err(error) => Err(error),
                        }
                    }
                    Owned::Writing | Owned::Pruning(_) => Ok(false),
                };
                if done.map_err(failure)? {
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
