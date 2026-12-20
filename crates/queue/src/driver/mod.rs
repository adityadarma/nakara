//! Built-in queue drivers, one file each:
//!
//! - `sync`: `MemoryQueue`, in-process;
//! - `database`: `DatabaseQueue`, rows in a table through `QueueDatabaseService`;
//! - `redis`: `RedisQueue` (feature `redis`, which depends on the `redis`
//!   library only, not on the `nakara-redis` module).
//!
//! Other backends (SQS, ...) implement `Queue` in the
//! application and are registered with `QueueProvider::extend`.

mod database;
mod memory;
#[cfg(feature = "redis")]
mod redis;

#[cfg(feature = "redis")]
pub use self::redis::RedisQueue;
pub use database::{
    DatabaseQueue, FailedRow, JobUpdate, NewJob, QueueDatabase, QueueDatabaseService, QueueTarget,
};
pub use memory::MemoryQueue;
