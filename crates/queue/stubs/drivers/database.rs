            (
                "database".into(),
                nakara::queue::QueueConnectionConfig::Database(nakara::queue::DatabaseQueueConfig {
                    table: env::string("QUEUE_TABLE").into(),
                    ..Default::default()
                }),
            ),
