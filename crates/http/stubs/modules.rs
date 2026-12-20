//! Application controllers, grouped by feature (`nakara make:module`, `make:controller`).
use nakara::prelude::*;

/// URLs only, built after every framework provider has booted. Services are
/// plain structs that controllers create; they need no provider.
pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        // nakara:routes:end
    ]
}
