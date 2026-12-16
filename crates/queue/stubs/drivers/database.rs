    // Run `make:queue-table` and `migrate` before using this connection.
    let config = config.connection(
        "database",
        nakara::queue::DatabaseQueueConfig::new()
            .connection(env::string("QUEUE_DB_CONNECTION"))
            .table(env::string("QUEUE_DB_TABLE")),
    );
