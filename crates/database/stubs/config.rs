use nakara::core::env::{self, EnvError};
use nakara::database::{ConnectionConfig, DatabaseConfig, DatabaseDriver, SslMode};

/// Named database connections.
/// `DB_CONNECTION` picks the default. Add `pgsql`, `mysql`, or `mariadb`
/// connections here, each with its own `DB_<NAME>_*` variables.
///
/// Pool settings are optional; the defaults are 10 connections at most, none
/// kept idle, 30 s to acquire one, 600 s idle timeout, and 1800 s lifetime.
/// `*_TIMEOUT` and `*_LIFETIME` are in seconds and 0 turns idle timeout and
/// lifetime off. `DB_PGSQL_SSL_MODE` is one of `disable`, `prefer`, `require`,
/// `verify-ca`, `verify-full`, and cannot be combined with `DB_PGSQL_URL`.
pub fn database() -> Result<DatabaseConfig, EnvError> {
    Ok(
        DatabaseConfig::new(env::string("DB_CONNECTION").default("sqlite"))
            .connection(
                "sqlite",
                ConnectionConfig::new(DatabaseDriver::Sqlite)
                    .database(env::string("DB_SQLITE_DATABASE"))
                    .max_connections(env::parse("DB_SQLITE_MAX_CONNECTIONS"))
                    .min_connections(env::parse("DB_SQLITE_MIN_CONNECTIONS"))
                    .acquire_timeout(env::parse("DB_SQLITE_ACQUIRE_TIMEOUT"))
                    .idle_timeout(env::parse("DB_SQLITE_IDLE_TIMEOUT"))
                    .max_lifetime(env::parse("DB_SQLITE_MAX_LIFETIME")),
            )
            .connection(
                "pgsql",
                ConnectionConfig::new(DatabaseDriver::Postgres)
                    .host(env::string("DB_PGSQL_HOST"))
                    .port(env::parse("DB_PGSQL_PORT"))
                    .username(env::string("DB_PGSQL_USERNAME"))
                    .password(env::string("DB_PGSQL_PASSWORD"))
                    .database(env::string("DB_PGSQL_DATABASE"))
                    .ssl_mode(env::parse::<SslMode>("DB_PGSQL_SSL_MODE"))
                    .max_connections(env::parse("DB_PGSQL_MAX_CONNECTIONS"))
                    .min_connections(env::parse("DB_PGSQL_MIN_CONNECTIONS"))
                    .acquire_timeout(env::parse("DB_PGSQL_ACQUIRE_TIMEOUT"))
                    .idle_timeout(env::parse("DB_PGSQL_IDLE_TIMEOUT"))
                    .max_lifetime(env::parse("DB_PGSQL_MAX_LIFETIME")),
            ),
    )
}
