//! Application-owned schedule source, registered in `providers/mod.rs` with
//! `ScheduleProvider::source`. Each task explicitly chooses its expression,
//! timezone, overlap, and one-server policy.

use nakara::schedule::{Schedule, ScheduleSource};

pub struct ApplicationSchedules;

impl ScheduleSource for ApplicationSchedules {
    fn schedules(&self) -> Vec<Schedule> {
        all()
    }
}

pub fn all() -> Vec<Schedule> {
    vec![
        // nakara:items:end
    ]
}
