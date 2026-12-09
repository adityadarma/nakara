use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use super::{ScheduleStore, StoreFuture};

#[derive(Default)]
struct State {
    occurrences: HashMap<String, Instant>,
    leases: HashMap<String, (String, Instant)>,
}

/// Process-local store for tests and one scheduler process. It supports
/// overlap leases but reports `distributed = false`, so `on_one_server`
/// definitions are rejected at startup.
#[derive(Default)]
pub struct MemoryScheduleStore(Mutex<State>);

impl MemoryScheduleStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn clean(state: &mut State, now: Instant) {
        state.occurrences.retain(|_, expires| *expires > now);
        state.leases.retain(|_, (_, expires)| *expires > now);
    }
}

impl ScheduleStore for MemoryScheduleStore {
    fn distributed(&self) -> bool {
        false
    }

    fn claim_occurrence<'a>(
        &'a self,
        key: &'a str,
        _owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        let mut state = self.state();
        let now = Instant::now();
        Self::clean(&mut state, now);
        let claimed = if state.occurrences.contains_key(key) {
            false
        } else {
            state.occurrences.insert(key.to_owned(), now + ttl);
            true
        };
        Box::pin(async move { Ok(claimed) })
    }

    fn acquire_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        let mut state = self.state();
        let now = Instant::now();
        Self::clean(&mut state, now);
        let acquired = if state.leases.contains_key(key) {
            false
        } else {
            state
                .leases
                .insert(key.to_owned(), (owner.to_owned(), now + ttl));
            true
        };
        Box::pin(async move { Ok(acquired) })
    }

    fn renew_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        let mut state = self.state();
        let now = Instant::now();
        Self::clean(&mut state, now);
        let renewed = match state.leases.get_mut(key) {
            Some((current, expires)) if current == owner => {
                *expires = now + ttl;
                true
            }
            _ => false,
        };
        Box::pin(async move { Ok(renewed) })
    }

    fn release_lease<'a>(&'a self, key: &'a str, owner: &'a str) -> StoreFuture<'a, bool> {
        let mut state = self.state();
        let released = state
            .leases
            .get(key)
            .is_some_and(|(current, _)| current == owner);
        if released {
            state.leases.remove(key);
        }
        Box::pin(async move { Ok(released) })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/store/memory.rs"]
mod tests;
