use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use super::{SessionFuture, SessionStore, StoredSession, now};

/// In-process `SessionStore` (`SessionDriverConfig::Memory`). Expired sessions
/// are removed when read.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, StoredSession>>);

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SessionStore for MemoryStore {
    fn read<'a>(&'a self, key: &'a str) -> SessionFuture<'a, Option<StoredSession>> {
        let mut sessions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found = match sessions.get(key) {
            Some(session) if session.expires_at <= now() => {
                sessions.remove(key);
                None
            }
            found => found.cloned(),
        };
        Box::pin(async move { Ok(found) })
    }

    fn write<'a>(
        &'a self,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                key.to_owned(),
                StoredSession {
                    payload: payload.to_owned(),
                    expires_at,
                },
            );
        Box::pin(async { Ok(()) })
    }

    fn destroy<'a>(&'a self, key: &'a str) -> SessionFuture<'a, ()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
        Box::pin(async { Ok(()) })
    }

    /// Removes this process's expired sessions under one lock, so no
    /// request sees a half-pruned map.
    fn prune(&self, before: i64) -> SessionFuture<'_, u64> {
        let mut sessions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let count = sessions.len();
        sessions.retain(|_, session| session.expires_at > before);
        let removed = (count - sessions.len()) as u64;
        Box::pin(async move { Ok(removed) })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/memory.rs"]
mod tests;
