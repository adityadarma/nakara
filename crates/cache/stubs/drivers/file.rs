            (
                "file".into(),
                nakara::cache::CacheStoreConfig::File(nakara::cache::FileStoreConfig {
                    path: env::string("CACHE_PATH").into(),
                }),
            ),
