    let config = config.connection(
        "sqlite",
        nakara::database::ConnectionConfig::new(nakara::database::DatabaseDriver::Sqlite)
            .database(env::string("DB_DATABASE"))
            .max_connections(env::parse("DB_MAX_CONNECTIONS"))
            .min_connections(env::parse("DB_MIN_CONNECTIONS"))
            .acquire_timeout(env::parse("DB_ACQUIRE_TIMEOUT"))
            .idle_timeout(env::parse("DB_IDLE_TIMEOUT"))
            .max_lifetime(env::parse("DB_MAX_LIFETIME")),
    );
