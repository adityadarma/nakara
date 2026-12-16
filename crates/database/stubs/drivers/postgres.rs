    let config = config.connection(
        "pgsql",
        nakara::database::ConnectionConfig::new(nakara::database::DatabaseDriver::Postgres)
            .host(env::string("DB_PGSQL_HOST"))
            .port(env::parse("DB_PGSQL_PORT"))
            .username(env::string("DB_PGSQL_USERNAME"))
            .password(env::string("DB_PGSQL_PASSWORD"))
            .database(env::string("DB_PGSQL_DATABASE"))
            .ssl_mode(env::parse::<nakara::database::SslMode>("DB_PGSQL_SSL_MODE"))
            .max_connections(env::parse("DB_PGSQL_MAX_CONNECTIONS"))
            .min_connections(env::parse("DB_PGSQL_MIN_CONNECTIONS"))
            .acquire_timeout(env::parse("DB_PGSQL_ACQUIRE_TIMEOUT"))
            .idle_timeout(env::parse("DB_PGSQL_IDLE_TIMEOUT"))
            .max_lifetime(env::parse("DB_PGSQL_MAX_LIFETIME")),
    );
