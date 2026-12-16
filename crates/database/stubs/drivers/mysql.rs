    let config = config.connection(
        "mysql",
        nakara::database::ConnectionConfig::new(nakara::database::DatabaseDriver::Mysql)
            .host(env::string("DB_MYSQL_HOST"))
            .port(env::parse("DB_MYSQL_PORT"))
            .username(env::string("DB_MYSQL_USERNAME"))
            .password(env::string("DB_MYSQL_PASSWORD"))
            .database(env::string("DB_MYSQL_DATABASE"))
            .max_connections(env::parse("DB_MYSQL_MAX_CONNECTIONS"))
            .min_connections(env::parse("DB_MYSQL_MIN_CONNECTIONS"))
            .acquire_timeout(env::parse("DB_MYSQL_ACQUIRE_TIMEOUT"))
            .idle_timeout(env::parse("DB_MYSQL_IDLE_TIMEOUT"))
            .max_lifetime(env::parse("DB_MYSQL_MAX_LIFETIME")),
    );
