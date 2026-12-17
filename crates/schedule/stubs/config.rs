use nakara::core::env::{self, EnvError};
use nakara::schedule::ScheduleConfig;

/// Scheduler coordination store. Tasks use the application timezone
/// (`APP_TIMEZONE`, `src/config/app.rs`); a task overrides it in
/// `src/schedules/mod.rs`.
pub fn schedule() -> Result<ScheduleConfig, EnvError> {
    let config = ScheduleConfig::new(env::string("SCHEDULE_STORE").default("{default}"));
{drivers}
    Ok(config)
}
