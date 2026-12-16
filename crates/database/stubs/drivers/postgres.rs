    let config = config.connection(
        "pgsql",
        nakara::database::ConnectionConfig::new(nakara::database::DatabaseDriver::Postgres)
            .host(env::string("DB_HOST"))
            .port(env::parse("DB_PORT"))
            .username(env::string("DB_USERNAME"))
            .password(env::string("DB_PASSWORD"))
            .database(env::string("DB_DATABASE"))
            .ssl_mode(env::parse::<nakara::database::SslMode>("DB_SSL_MODE"))
            .max_connections(env::parse("DB_MAX_CONNECTIONS"))
            .min_connections(env::parse("DB_MIN_CONNECTIONS"))
            .acquire_timeout(env::parse("DB_ACQUIRE_TIMEOUT"))
            .idle_timeout(env::parse("DB_IDLE_TIMEOUT"))
            .max_lifetime(env::parse("DB_MAX_LIFETIME")),
    );
