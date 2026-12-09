//! Configuration shared by the application as a whole.
//!
//! Add global settings here; framework service settings remain in their own
//! `config/<service>.rs` files.

use nakara::core::{ApplicationKey, env};

/// Application bootstrap settings. `APP_KEY` is required by reversible
/// encryption and must be unique, random, and never committed.
pub fn app() -> Result<ApplicationKey, env::EnvError> {
    Ok(ApplicationKey::new(env::required("APP_KEY")))
}
