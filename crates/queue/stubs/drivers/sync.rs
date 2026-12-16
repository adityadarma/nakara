    // Keeps jobs in this process; use `redis` or `database` for separate workers.
    let config = config.connection("sync", nakara::queue::QueueConnectionConfig::Memory);
