//! Controllers of this application. `make:controller` adds each one to
//! `routes()`. Controllers inside a module are listed in `modules/mod.rs`.

use nakara::prelude::*;

/// URLs only, built after every framework provider has booted. Services are
/// plain structs that controllers create; they need no provider.
pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        // nakara:routes:end
    ]
}
