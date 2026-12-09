use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::{Cache, CacheFuture};

/// In-process store (`CacheStoreConfig::Memory`). Expired keys are removed
/// when read.
#[derive(Default)]
pub struct MemoryCache(Mutex<HashMap<String, (Vec<u8>, Instant)>>);

impl Cache for MemoryCache {
    fn get<'a>(&'a self, key: &'a str) -> CacheFuture<'a, Option<Vec<u8>>> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if map
            .get(key)
            .is_some_and(|(_, expires)| Instant::now() >= *expires)
        {
            map.remove(key);
        }
        let value = map.get(key).map(|(value, _)| value.clone());
        Box::pin(async move { Ok(value) })
    }

    fn set<'a>(&'a self, key: &'a str, value: Vec<u8>, ttl: Duration) -> CacheFuture<'a, ()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), (value, Instant::now() + ttl));
        Box::pin(async { Ok(()) })
    }

    fn delete<'a>(&'a self, key: &'a str) -> CacheFuture<'a, ()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
        Box::pin(async { Ok(()) })
    }

    /// Empties this process's map; other processes keep their own.
    fn clear(&self) -> CacheFuture<'_, u64> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let removed = map.len() as u64;
        map.clear();
        Box::pin(async move { Ok(removed) })
    }

    fn prune(&self) -> CacheFuture<'_, u64> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = map.len();
        let now = Instant::now();
        map.retain(|_, (_, expires)| *expires > now);
        let removed = (before - map.len()) as u64;
        Box::pin(async move { Ok(removed) })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/memory.rs"]
mod tests;
