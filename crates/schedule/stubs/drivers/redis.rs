            (
                "redis".into(),
                nakara::schedule::ScheduleStoreConfig::Redis(nakara::schedule::RedisScheduleStoreConfig {
                    namespace: env::string("SCHEDULE_NAMESPACE").into(),
                    ..Default::default()
                }),
            ),
