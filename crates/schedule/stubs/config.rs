use nakara::core::env::{self, EnvError};
use nakara::schedule::{ScheduleConfig, ScheduleStoreConfig};

/// Scheduler default timezone and coordination store. A task may override
/// the IANA timezone in `src/schedules/mod.rs`.
pub fn schedule() -> Result<ScheduleConfig, EnvError> {
    Ok(
        ScheduleConfig::new(env::string("SCHEDULE_STORE").default("array"))
            .timezone(env::string("SCHEDULE_TIMEZONE").default("UTC"))
            .store("array", ScheduleStoreConfig::Memory),
    )
}
