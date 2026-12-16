    let config = config.connection(
        "redis",
        nakara::queue::RedisQueueConfig::new()
            .connection(env::string("QUEUE_REDIS_CONNECTION").default("default"))
            .namespace(env::string("QUEUE_REDIS_NAMESPACE")),
    );
