use std::time::Duration;

use nakara::core::{
    Setting,
    env::{self, EnvError},
};
use nakara::queue::QueueConfig;

pub fn queue() -> Result<QueueConfig, EnvError> {
    Ok(QueueConfig {
        default: env::string("QUEUE_CONNECTION").default("{default}").into(),
        job_timeout: Setting::from(env::parse::<u64>("QUEUE_JOB_TIMEOUT")).map(Duration::from_secs),
        connections: [
{drivers}
        ]
        .into(),
        events: env::parse("QUEUE_EVENTS").into(),
        ..Default::default()
    })
}
