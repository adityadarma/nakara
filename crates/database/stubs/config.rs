use nakara::core::env::{self, EnvError};
use nakara::database::DatabaseConfig;

pub fn database() -> Result<DatabaseConfig, EnvError> {
    Ok(DatabaseConfig {
        default: env::string("DB_CONNECTION").default("{default}").into(),
        connections: [
{drivers}
        ]
        .into(),
        events: env::parse("DB_EVENTS").into(),
    })
}
