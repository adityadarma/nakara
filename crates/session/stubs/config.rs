use nakara::core::env::{self, EnvError};
use nakara::session::SessionConfig;

/// Driver in use and each chosen driver's settings. `SESSION_DRIVER` picks the
/// driver. The encrypted `cookie` driver derives its key from the
/// application-wide `APP_KEY`.
pub fn session() -> Result<SessionConfig, EnvError> {
    let config = SessionConfig::new(env::string("SESSION_DRIVER").default("{default}"))
        .lifetime_seconds(env::parse("SESSION_LIFETIME"))
        .secure(env::parse("SESSION_COOKIE_SECURE"));
{drivers}
    Ok(config)
}
