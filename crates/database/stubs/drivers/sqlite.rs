    let config = config.connection(
        "sqlite",
        nakara::database::ConnectionConfig::new(nakara::database::DatabaseDriver::Sqlite)
            .database(env::string("DB_SQLITE_DATABASE"))
            .max_connections(env::parse("DB_SQLITE_MAX_CONNECTIONS"))
            .min_connections(env::parse("DB_SQLITE_MIN_CONNECTIONS"))
            .acquire_timeout(env::parse("DB_SQLITE_ACQUIRE_TIMEOUT"))
            .idle_timeout(env::parse("DB_SQLITE_IDLE_TIMEOUT"))
            .max_lifetime(env::parse("DB_SQLITE_MAX_LIFETIME")),
    );
