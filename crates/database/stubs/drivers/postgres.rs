            (
                "pgsql".into(),
                nakara::database::ConnectionConfig {
                    driver: nakara::database::DatabaseDriver::Postgres,
                    host: env::string("DB_HOST").into(),
                    port: env::parse("DB_PORT").into(),
                    username: env::string("DB_USERNAME").into(),
                    password: env::string("DB_PASSWORD").into(),
                    database: env::string("DB_DATABASE").into(),
                    ssl_mode: env::parse::<nakara::database::SslMode>("DB_SSL_MODE").into(),
                    max_connections: env::parse("DB_MAX_CONNECTIONS").into(),
                    min_connections: env::parse("DB_MIN_CONNECTIONS").into(),
                    acquire_timeout: env::parse("DB_ACQUIRE_TIMEOUT").into(),
                    idle_timeout: env::parse("DB_IDLE_TIMEOUT").into(),
                    max_lifetime: env::parse("DB_MAX_LIFETIME").into(),
                    ..Default::default()
                },
            ),
