    let config = config.store(
        "redis",
        nakara::schedule::RedisScheduleStoreConfig::new()
            .connection(env::string("SCHEDULE_REDIS_CONNECTION"))
            .namespace(env::string("SCHEDULE_REDIS_NAMESPACE")),
    );
