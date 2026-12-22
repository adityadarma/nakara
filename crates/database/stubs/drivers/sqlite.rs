            (
                "sqlite".into(),
                nakara::database::ConnectionConfig {
                    driver: nakara::database::DatabaseDriver::Sqlite,
                    database: env::string("DB_DATABASE").into(),
                    max_connections: env::parse("DB_MAX_CONNECTIONS").into(),
                    min_connections: env::parse("DB_MIN_CONNECTIONS").into(),
                    acquire_timeout: env::parse("DB_ACQUIRE_TIMEOUT").into(),
                    idle_timeout: env::parse("DB_IDLE_TIMEOUT").into(),
                    max_lifetime: env::parse("DB_MAX_LIFETIME").into(),
                    ..Default::default()
                },
            ),
