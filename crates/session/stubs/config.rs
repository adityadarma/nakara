use nakara::core::env::{self, EnvError};
use nakara::session::SessionConfig;

pub fn session() -> Result<SessionConfig, EnvError> {
    Ok(SessionConfig {
        driver: env::string("SESSION_DRIVER").default("{default}").into(),
        lifetime_seconds: env::parse("SESSION_LIFETIME").into(),
        secure: env::parse("SESSION_COOKIE_SECURE").into(),
        drivers: [
{drivers}
        ]
        .into(),
        ..Default::default()
    })
}
