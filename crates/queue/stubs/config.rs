use nakara::core::env::{self, EnvError};
use nakara::queue::QueueConfig;

/// Default connection and each chosen connection's settings.
/// `QUEUE_CONNECTION` picks the default.
pub fn queue() -> Result<QueueConfig, EnvError> {
    let config = QueueConfig::new(env::string("QUEUE_CONNECTION").default("{default}"))
        .job_timeout_secs(env::parse("QUEUE_JOB_TIMEOUT"));
{drivers}
    Ok(config)
}
