    let config = config.driver(
        "database",
        nakara::session::DatabaseDriverConfig::new()
            .connection(env::string("SESSION_DB_CONNECTION"))
            .table(env::string("SESSION_DB_TABLE")),
    );
