            (
                "redis".into(),
                nakara::queue::QueueConnectionConfig::Redis(nakara::queue::RedisQueueConfig {
                    namespace: env::string("QUEUE_NAMESPACE").into(),
                    ..Default::default()
                }),
            ),
