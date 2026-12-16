    let config = config.store(
        "redis",
        nakara::cache::RedisStoreConfig::new()
            .connection(env::string("CACHE_REDIS_CONNECTION").default("cache"))
            .prefix(env::string("CACHE_PREFIX")),
    );
