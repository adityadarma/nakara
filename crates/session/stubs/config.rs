use nakara::core::env::{self, EnvError};
use nakara::session::{FileDriverConfig, SessionConfig, SessionDriverConfig};

/// Driver in use and each driver's settings. The encrypted `cookie` driver
/// derives its key from the application-wide `APP_KEY`.
/// `SESSION_DRIVER` picks the driver.
pub fn session() -> Result<SessionConfig, EnvError> {
    Ok(
        SessionConfig::new(env::string("SESSION_DRIVER").default("array"))
            .lifetime_seconds(env::parse("SESSION_LIFETIME"))
            .secure(env::parse("SESSION_COOKIE_SECURE"))
            .driver("array", SessionDriverConfig::Memory)
            .driver(
                "file",
                FileDriverConfig::new().path(env::string("SESSION_FILES_PATH")),
            ),
    )
}
