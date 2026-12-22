            (
                "redis".into(),
                nakara::cache::CacheStoreConfig::Redis(nakara::cache::RedisStoreConfig {
                    prefix: env::string("CACHE_PREFIX").into(),
                    ..Default::default()
                }),
            ),
