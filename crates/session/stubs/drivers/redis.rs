    let config = config.driver(
        "redis",
        nakara::session::RedisDriverConfig::new()
            .connection(env::string("SESSION_REDIS_CONNECTION"))
            .prefix(env::string("SESSION_REDIS_PREFIX")),
    );
