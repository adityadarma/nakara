//! Configuration shared by the application as a whole.
//!
//! Add global settings here; framework service settings remain in their own
//! `config/<service>.rs` files.

use nakara::core::{ApplicationConfig, env};

/// Settings of the application itself, whatever its mode: HTTP server,
/// worker, scheduler, or console.
///
/// - `APP_KEY`: secret for reversible encryption (`crypt`, cookie sessions).
///   At least 32 random bytes, unique per environment, never committed. It is
///   optional here; the service that needs it reports when it is missing.
/// - `APP_TIMEZONE`: IANA name such as `Asia/Jakarta`. Services that work in
///   local time, like the scheduler, use it as their default. Stored
///   timestamps stay in UTC. Defaults to `UTC`.
pub fn app() -> Result<ApplicationConfig, env::EnvError> {
    Ok(ApplicationConfig::new()
        .key(env::string("APP_KEY"))
        .timezone(env::string("APP_TIMEZONE")))
}
