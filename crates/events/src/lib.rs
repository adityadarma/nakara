//! Application events for Nakara: define event structs, listen to them with
//! async listeners, and emit them from handlers, jobs, tasks, and commands.
//!
//! `Emitter` holds the listeners. `EventProvider` binds one in the container
//! and registers listeners at startup. `make:event` and `make:listener`
//! generate the files.

mod emitter;
mod module;
#[cfg(feature = "scaffold")]
mod scaffold;

pub use emitter::{Emitter, ListenerFuture, ListenerId};
pub use module::EventProvider;
