//! Application-owned queue source, registered in `providers/mod.rs` with
//! `QueueProvider::source`. `make:job` adds entries to the list below.

use std::sync::Arc;

use nakara::queue::{JobHandler, JobSource};

nakara::queue::jobs![
    // nakara:items:end
];

pub struct ApplicationJobs;

impl JobSource for ApplicationJobs {
    fn jobs(&self) -> Vec<Arc<dyn JobHandler>> {
        all()
    }
}
