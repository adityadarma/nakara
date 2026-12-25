//! Application events: define your own event types, listen to them, and emit
//! them from anywhere.
//!
//! An event is any `Send + Sync + 'static` type. Listeners are keyed by that
//! type, so `emitter.on(|event: Arc<UserRegistered>| async { .. })` runs for
//! every emitted `UserRegistered` and for nothing else.
//!
//! `emit` awaits the listeners one at a time in registration order. A slow
//! listener delays the code that emitted the event, so spawn a task for work
//! the emitter does not need to wait for. A listener that panics is logged and
//! skipped; it never fails the code that emitted the event, and later
//! listeners still run.
//!
//! Framework crates keep their own typed buses (`nakara_core::EventBus`).
//! `Emitter` is for events of the application itself.

use std::{
    any::{Any, TypeId, type_name},
    collections::HashMap,
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard},
    task::{Context, Poll},
};

/// The future a listener returns.
pub type ListenerFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

type Handler = Arc<dyn Fn(Arc<dyn Any + Send + Sync>) -> ListenerFuture + Send + Sync>;

/// Identifies one registered listener, for `Emitter::off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListenerId(u64);

struct Entry {
    id: ListenerId,
    once: bool,
    handler: Handler,
}

#[derive(Default)]
struct State {
    next_id: u64,
    listeners: HashMap<TypeId, Vec<Entry>>,
}

/// Registers listeners and emits events. Clones share the same listeners.
///
/// ```ignore
/// struct UserRegistered { id: u64 }
///
/// emitter.on(|event: Arc<UserRegistered>| async move {
///     send_welcome_mail(event.id).await;
/// });
/// emitter.emit(UserRegistered { id: 1 }).await;
/// ```
#[derive(Clone, Default)]
pub struct Emitter {
    state: Arc<Mutex<State>>,
}

impl Emitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls `listener` for every `E` emitted after this call.
    pub fn on<E, F, Fut>(&self, listener: F) -> ListenerId
    where
        E: Send + Sync + 'static,
        F: Fn(Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.add(listener, false)
    }

    /// Like `on`, but the listener is removed before its first call, so it
    /// runs for one event at most.
    pub fn once<E, F, Fut>(&self, listener: F) -> ListenerId
    where
        E: Send + Sync + 'static,
        F: Fn(Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.add(listener, true)
    }

    /// Removes a listener. Returns whether it was still registered.
    pub fn off(&self, id: ListenerId) -> bool {
        let mut state = self.lock();
        let mut removed = false;
        for entries in state.listeners.values_mut() {
            let before = entries.len();
            entries.retain(|entry| entry.id != id);
            removed |= entries.len() != before;
        }
        state.listeners.retain(|_, entries| !entries.is_empty());
        removed
    }

    /// Removes every listener of `E`.
    pub fn clear<E: 'static>(&self) {
        self.lock().listeners.remove(&TypeId::of::<E>());
    }

    pub fn listener_count<E: 'static>(&self) -> usize {
        self.lock()
            .listeners
            .get(&TypeId::of::<E>())
            .map_or(0, Vec::len)
    }

    pub fn has_listeners<E: 'static>(&self) -> bool {
        self.listener_count::<E>() > 0
    }

    /// Calls every listener of `E` in registration order and waits for each
    /// one. Does nothing when `E` has no listener.
    pub async fn emit<E: Send + Sync + 'static>(&self, event: E) {
        let handlers = self.take_handlers(TypeId::of::<E>());
        if handlers.is_empty() {
            return;
        }
        let event: Arc<dyn Any + Send + Sync> = Arc::new(event);
        for handler in handlers {
            let started = catch_unwind(AssertUnwindSafe(|| handler(event.clone())));
            let panicked = match started {
                Ok(future) => CatchPanic(future).await.is_err(),
                Err(_) => true,
            };
            if panicked {
                tracing::error!(
                    target: "nakara.event",
                    event = type_name::<E>(),
                    "event listener panicked"
                );
            }
        }
    }

    fn add<E, F, Fut>(&self, listener: F, once: bool) -> ListenerId
    where
        E: Send + Sync + 'static,
        F: Fn(Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let handler: Handler = Arc::new(move |event| match event.downcast::<E>() {
            Ok(event) => Box::pin(listener(event)) as ListenerFuture,
            Err(_) => Box::pin(async {}) as ListenerFuture,
        });
        let mut state = self.lock();
        let id = ListenerId(state.next_id);
        state.next_id += 1;
        state
            .listeners
            .entry(TypeId::of::<E>())
            .or_default()
            .push(Entry { id, once, handler });
        id
    }

    /// Snapshots the handlers of one event type and drops the `once` entries,
    /// so a concurrent emit cannot call a `once` listener twice. The lock is
    /// released before any listener runs.
    fn take_handlers(&self, event: TypeId) -> Vec<Handler> {
        let mut state = self.lock();
        let Some(entries) = state.listeners.get_mut(&event) else {
            return Vec::new();
        };
        let handlers = entries.iter().map(|entry| entry.handler.clone()).collect();
        entries.retain(|entry| !entry.once);
        if entries.is_empty() {
            state.listeners.remove(&event);
        }
        handlers
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl std::fmt::Debug for Emitter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let listeners: usize = self.lock().listeners.values().map(Vec::len).sum();
        f.debug_struct("Emitter")
            .field("listeners", &listeners)
            .finish()
    }
}

/// Polls a listener future and turns a panic into an `Err`.
struct CatchPanic(ListenerFuture);

impl Future for CatchPanic {
    type Output = std::thread::Result<()>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(())) => Poll::Ready(Ok(())),
            Err(panic) => Poll::Ready(Err(panic)),
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/emitter.rs"]
mod tests;
