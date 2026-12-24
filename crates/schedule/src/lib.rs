//! Modular Nakara scheduler following ADR-0001.
//!
//! Of the framework this crate depends only on `nakara-core`. Applications
//! register explicit `ScheduleSource`s; tasks may resolve application
//! services from `ScheduleContext::container` without coupling this crate
//! to database, queue, cache, Redis, or HTTP crates.

mod commands;
mod config;
mod event;
mod expression;
mod module;
mod runner;
pub mod store;
mod task;

pub use commands::schedule_commands;
#[cfg(feature = "redis")]
pub use config::RedisScheduleStoreConfig;
pub use config::{ScheduleConfig, ScheduleStoreConfig};
pub use event::{FailureKind, ScheduleEvent, ScheduledRun, SkipReason};
pub use expression::CronExpression;
pub use module::ScheduleProvider;
pub use runner::{
    ClockFuture, OccurrenceOutcome, OccurrenceResult, ScheduleClock, ScheduleInfo, ScheduleManager,
    SystemScheduleClock, TASK_EVENTS, TickReport,
};
#[cfg(feature = "redis")]
pub use store::RedisScheduleStore;
pub use store::{MemoryScheduleStore, ScheduleStore, ScheduleStoreContext, StoreFactory};
pub use task::{Schedule, ScheduleContext, ScheduleFuture, ScheduledTask};

/// Application/package-owned explicit schedule definitions.
pub trait ScheduleSource: Send + Sync + 'static {
    fn schedules(&self) -> Vec<Schedule>;
}

pub mod prelude {
    pub use crate::{
        Schedule, ScheduleConfig, ScheduleContext, ScheduleManager, ScheduleProvider,
        ScheduleSource, ScheduledTask,
    };
}
