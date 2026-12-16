    let config = config.connection(
        "mariadb",
        nakara::database::ConnectionConfig::new(nakara::database::DatabaseDriver::Mariadb)
            .host(env::string("DB_MARIADB_HOST"))
            .port(env::parse("DB_MARIADB_PORT"))
            .username(env::string("DB_MARIADB_USERNAME"))
            .password(env::string("DB_MARIADB_PASSWORD"))
            .database(env::string("DB_MARIADB_DATABASE"))
            .max_connections(env::parse("DB_MARIADB_MAX_CONNECTIONS"))
            .min_connections(env::parse("DB_MARIADB_MIN_CONNECTIONS"))
            .acquire_timeout(env::parse("DB_MARIADB_ACQUIRE_TIMEOUT"))
            .idle_timeout(env::parse("DB_MARIADB_IDLE_TIMEOUT"))
            .max_lifetime(env::parse("DB_MARIADB_MAX_LIFETIME")),
    );
