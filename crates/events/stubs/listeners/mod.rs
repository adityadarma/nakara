//! Application listeners, registered in `providers/mod.rs` with
//! `EventProvider::listeners`. `make:listener` adds entries to `register`,
//! which runs once at boot, after every provider has bound its services.

use nakara::core::{Container, Result};
use nakara::events::Emitter;

pub fn register(emitter: &Emitter, container: &Container) -> Result<()> {
    let _ = (emitter, container);
    // nakara:items:end
    Ok(())
}
