            (
                "database".into(),
                nakara::cache::CacheStoreConfig::Database(nakara::cache::DatabaseStoreConfig {
                    table: env::string("CACHE_TABLE").into(),
                    ..Default::default()
                }),
            ),
