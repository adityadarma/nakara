//! Nakara facade. Only `core` is always available; every other crate is
//! enabled through a Cargo feature of the same name. Feature crates do not
//! depend on each other. `authentication`, `session`, and `validation`
//! enable `http`; with `session`, `authentication` also gets its `session`
//! guard. With `session` and `database`, `DatabaseProvider` binds the SQL
//! implementation of the session database adapter.
//! With `redis`, `session`, `cache`, `queue`, and `schedule` get their built-in Redis drivers/stores;
//! they find the connections `nakara::redis` binds by name in the container.

#[cfg(feature = "authentication")]
pub use nakara_authentication as authentication;
#[cfg(feature = "authorization")]
pub use nakara_authorization as authorization;
#[cfg(feature = "cache")]
pub use nakara_cache as cache;
pub use nakara_core as core;
#[cfg(feature = "crypt")]
pub use nakara_crypt as crypt;
#[cfg(feature = "database")]
pub use nakara_database as database;
/// `AppError`, the error of a service. Needs `http`.
#[cfg(feature = "http")]
pub mod error;
#[cfg(feature = "events")]
pub use nakara_events as events;
#[cfg(feature = "hash")]
pub use nakara_hash as hash;
#[cfg(feature = "http")]
pub use nakara_http as http;
#[cfg(feature = "logging")]
pub use nakara_logging as logging;
#[cfg(feature = "mail")]
pub use nakara_mail as mail;
#[cfg(feature = "queue")]
pub use nakara_queue as queue;
#[cfg(feature = "redis")]
pub use nakara_redis as redis;
#[cfg(feature = "schedule")]
pub use nakara_schedule as schedule;
#[cfg(feature = "session")]
pub use nakara_session as session;
#[cfg(feature = "storage")]
pub use nakara_storage as storage;
#[cfg(feature = "validation")]
pub use nakara_validation as validation;
#[cfg(feature = "view")]
pub use nakara_view as view;

pub mod prelude {
    #[cfg(feature = "authentication")]
    pub use crate::authentication::AuthConfig;
    pub use crate::core::{
        Application, ApplicationBuilder, ApplicationConfig, ApplicationKey, Command,
        CommandContext, CommandFuture, CommandResult, Config, ConsoleKernel, Container,
        CorrelationId, ExecutionMode, FrameworkError, InitContext, Lifecycle, Provider,
        ProviderContext, ProviderFuture, ProviderSelection, RegisterContext, Result,
    };
    #[cfg(feature = "crypt")]
    pub use crate::crypt::{Crypt, CryptConfig, CryptProvider};
    #[cfg(feature = "database")]
    pub use crate::database::{
        Aggregate, BelongsTo, ColumnTrait, Comparison, Cond, ConditionBuilder, Conditions, Cursor,
        Database, DatabaseConfig, DatabaseModel, DatabaseProvider, DatabaseScope,
        DatabaseTransaction, Db, DeleteBuilder, FromQueryResult, HasMany, HasManyThrough, HasOne,
        InsertBuilder, Join, JoinedQuery, Loaded, ManyToMany, Model, ModelHooks, ModelQuery,
        MutationResult, OnConflict, Order, Original, Page, PageRequest, Paginator, Pools, Preload,
        PreloadExt, QueryBuilder, QueryChain, QueryValue, Selector, Subquery,
        TransactionDeleteBuilder, TransactionInsertBuilder, TransactionUpdateBuilder,
        UpdateBuilder,
    };
    #[cfg(feature = "database")]
    pub use crate::database::{builder, orm};
    #[cfg(feature = "events")]
    pub use crate::events::{Emitter, EventProvider};
    #[cfg(feature = "hash")]
    pub use crate::hash::Hash;
    #[cfg(feature = "http")]
    pub use crate::http::{
        ConsoleServe, HttpApplication, HttpError, HttpKernel, HttpMiddleware, HttpResult, Inject,
        Json, JsonResponse, Query, Routes, ServeCommand, ServerConfig, controller,
    };
    #[cfg(feature = "logging")]
    pub use crate::logging::{LogColor, LogFormat, LoggingConfig};
    #[cfg(feature = "mail")]
    pub use crate::mail::{MailConfig, MailManager, MailMessage, MailProvider};
    #[cfg(feature = "queue")]
    pub use crate::queue::QueueConfig;
    #[cfg(feature = "schedule")]
    pub use crate::schedule::{Schedule, ScheduleConfig, ScheduleProvider};
    #[cfg(feature = "session")]
    pub use crate::session::{Session, SessionDriverConfig};
    #[cfg(feature = "storage")]
    pub use crate::storage::{StorageConfig, StorageManager, StorageProvider};
    #[cfg(feature = "view")]
    pub use crate::view::{ViewConfig, ViewManager, ViewProvider};
}
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
