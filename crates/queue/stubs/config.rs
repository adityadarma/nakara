use nakara::core::env::{self, EnvError};
use nakara::queue::{QueueConfig, QueueConnectionConfig};

/// Default connection and named connections.
/// `QUEUE_CONNECTION` picks the default. `sync` keeps jobs in this
/// process; add a `RedisQueueConfig` connection for separate workers.
/// To store jobs in a table, import `DatabaseQueueConfig`, add
/// `.connection("database", DatabaseQueueConfig::new())`, list `database` in
/// the provider's `depends_on`, run `make:queue-table` and `migrate`, then set
/// `QUEUE_CONNECTION=database`. Every connection is built at startup, so add it
/// only in an application that has the database module.
pub fn queue() -> Result<QueueConfig, EnvError> {
    Ok(
        QueueConfig::new(env::string("QUEUE_CONNECTION").default("sync"))
            .job_timeout_secs(env::parse("QUEUE_JOB_TIMEOUT"))
            .connection("sync", QueueConnectionConfig::Memory),
    )
}
