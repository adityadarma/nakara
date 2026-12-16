use nakara::core::env::{self, EnvError};
use nakara::schedule::ScheduleConfig;

/// Scheduler default timezone and coordination store. A task may override
/// the IANA timezone in `src/schedules/mod.rs`.
pub fn schedule() -> Result<ScheduleConfig, EnvError> {
    let config = ScheduleConfig::new(env::string("SCHEDULE_STORE").default("{default}"))
        .timezone(env::string("SCHEDULE_TIMEZONE").default("UTC"));
{drivers}
    Ok(config)
}
