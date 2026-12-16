    let config = config.store(
        "database",
        nakara::cache::DatabaseStoreConfig::new()
            .connection(env::string("CACHE_DB_CONNECTION"))
            .table(env::string("CACHE_DB_TABLE")),
    );
