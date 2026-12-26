//! A small, typed event bus shared by the framework crates.
//!
//! Each crate owns its event type (`DatabaseEvent`, `JobEvent`, ...) and one
//! `EventBus` of it. Applications register listeners with `listen`, or with
//! `listen` on the crate's provider. Listeners run synchronously where the
//! event happens, so keep them short and spawn a task for slow work. A
//! listener that panics is logged and skipped; it never fails the operation
//! that emitted the event.
//!
//! A framework crate turns its bus off unless the application's config for
//! that crate sets `events` to `true`. A disabled bus keeps its listeners
//! and never calls them.

use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// A registered listener of events of type `E`.
pub type Listener<E> = Arc<dyn Fn(&E) + Send + Sync>;

/// Calls one listener. A panic is logged under `nakara.event` and swallowed,
/// so a listener never fails the operation that emitted the event. Buses of
/// the framework crates that cannot use `EventBus` call listeners through it.
pub fn call_listener(call: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(call)).is_err() {
        tracing::error!(target: "nakara.event", "event listener panicked");
    }
}

/// Listeners of one event type. Clones share the same listeners and the
/// same enabled flag. A new bus is enabled.
///
/// Listeners are added at startup and read on every emit, so the list is an
/// `Arc` that `emit` shares instead of copying. Adding a listener while an
/// emit is running copies the list once and leaves that emit unchanged.
pub struct EventBus<E> {
    listeners: Arc<RwLock<Arc<Vec<Listener<E>>>>>,
    enabled: Arc<AtomicBool>,
}

impl<E> EventBus<E> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a listener. It receives every event emitted after this call,
    /// while the bus is enabled.
    pub fn listen(&self, listener: impl Fn(&E) + Send + Sync + 'static) {
        self.listen_arc(Arc::new(listener));
    }

    pub fn listen_arc(&self, listener: Listener<E>) {
        let mut listeners = self
            .listeners
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::make_mut(&mut listeners).push(listener);
    }

    /// Turns the bus on or off for every clone of it.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Whether no listener is registered.
    pub fn is_empty(&self) -> bool {
        self.listeners
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty()
    }

    /// Calls every listener, unless the bus is disabled.
    pub fn emit(&self, event: &E) {
        if !self.is_enabled() {
            return;
        }
        let listeners = Arc::clone(
            &self
                .listeners
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        for listener in listeners.iter() {
            call_listener(|| listener(event));
        }
    }

    /// Builds the event only when the bus is enabled and has a listener.
    pub fn emit_with(&self, build: impl FnOnce() -> E) {
        if self.is_enabled() && !self.is_empty() {
            self.emit(&build());
        }
    }
}

impl<E> Default for EventBus<E> {
    fn default() -> Self {
        Self {
            listeners: Arc::default(),
            enabled: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl<E> Clone for EventBus<E> {
    fn clone(&self) -> Self {
        Self {
            listeners: self.listeners.clone(),
            enabled: self.enabled.clone(),
        }
    }
}

impl<E> fmt::Debug for EventBus<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let listeners = self
            .listeners
            .read()
            .map(|listeners| listeners.len())
            .unwrap_or_default();
        f.debug_struct("EventBus")
            .field("enabled", &self.is_enabled())
            .field("listeners", &listeners)
            .finish()
    }
}

#[cfg(test)]
#[path = "../tests/unit/event.rs"]
mod tests;
