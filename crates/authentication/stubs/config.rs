use nakara::authentication::AuthConfig;
use nakara::core::env::{self, EnvError};

/// Guards and the drivers behind them. `AUTH_GUARD` picks the default guard.
/// The application provides its credential store in its own module.
pub fn auth() -> Result<AuthConfig, EnvError> {
    let config = AuthConfig::new(env::string("AUTH_GUARD").default("{default}"));
{drivers}
    Ok(config)
}
