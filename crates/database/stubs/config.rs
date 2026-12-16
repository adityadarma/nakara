use nakara::core::env::{self, EnvError};
use nakara::database::DatabaseConfig;

/// Named database connections: one for each chosen driver.
/// `DB_CONNECTION` picks the default. Connections read the plain `DB_*`
/// variables, so several database drivers share them.
///
/// Pool settings are optional; the defaults are 10 connections at most, none
/// kept idle, 30 s to acquire one, 600 s idle timeout, and 1800 s lifetime.
/// `*_TIMEOUT` and `*_LIFETIME` are in seconds and 0 turns idle timeout and
/// lifetime off. `DB_SSL_MODE` is one of `disable`, `prefer`, `require`,
/// `verify-ca`, `verify-full`.
pub fn database() -> Result<DatabaseConfig, EnvError> {
    let config = DatabaseConfig::new(env::string("DB_CONNECTION").default("{default}"));
{drivers}
    Ok(config)
}
