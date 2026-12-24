use nakara::core::env::{self, EnvError};
use nakara::schedule::ScheduleConfig;

pub fn schedule() -> Result<ScheduleConfig, EnvError> {
    Ok(ScheduleConfig {
        store: env::string("SCHEDULE_STORE").default("{default}").into(),
        stores: [
{drivers}
        ]
        .into(),
        events: env::parse("SCHEDULE_EVENTS").into(),
        ..Default::default()
    })
}
