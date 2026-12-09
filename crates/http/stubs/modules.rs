//! Application route modules, one folder per feature (`nakara make:module`).
use nakara::prelude::*;

/// URLs only, built after every framework provider has booted. Services are
/// plain structs that controllers create; they need no provider.
pub fn routes() -> Vec<Box<dyn RouteModule>> {
    vec![
        // nakara:routes:end
    ]
}
