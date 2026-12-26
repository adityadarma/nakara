extern crate self as nakara;

/// Internal facade path used by `#[derive(Model)]` when the database crate
/// itself exercises the derive macro. Applications use `nakara::database`.
pub mod database {
    pub use crate::*;
}

/// Fluent SQL construction and mutation execution.
///
/// This is the builder layer: table identifiers, predicates, joins,
/// projections, mutations, and transaction-scoped mutation builders. It does
/// not require an application model type.
pub mod builder;
pub mod commands;
mod db;

/// Typed model hydration, persistence helpers, pagination, and relations.
///
/// This is the ORM layer. It uses the builder layer internally but does not
/// expose SQLx rows to application services.
pub mod orm;

#[cfg(feature = "cache")]
mod cache;
mod connection;
mod error;
pub mod event;
pub mod migration;
mod observability;
#[cfg(feature = "scaffold")]
pub mod scaffold;
pub mod seeder;
#[cfg(feature = "cache")]
pub use cache::SqlCacheDatabase;
#[cfg(feature = "queue")]
mod queue;
#[cfg(feature = "queue")]
pub use queue::SqlQueueDatabase;
#[cfg(feature = "session")]
mod session;
#[cfg(feature = "session")]
pub use session::SqlSessionDatabase;
#[cfg(feature = "hash")]
mod hashing;
#[cfg(feature = "hash")]
pub use hashing::set_default_hash;
#[cfg(feature = "authentication")]
mod authentication;
#[cfg(feature = "authentication")]
mod credentials;
#[cfg(feature = "authentication")]
pub use authentication::{DatabaseAuthBuilderExt, DatabaseAuthProvider, DatabaseUserProvider};
pub use builder::{
    Aggregate, Comparison, Cond, ConditionBuilder, Conditions, DeleteBuilder, DynExecutor,
    ErasedExecutor, Executor, FromQueryResult, Identifier, InsertBuilder, Join, MutationResult,
    OnConflict, Order, QueryBuilder, QueryChain, QueryResult, QueryValue, Selector, Subquery,
    TransactionDeleteBuilder, TransactionInsertBuilder, TransactionUpdateBuilder, UpdateBuilder,
    WhereClause,
};
pub use commands::database_commands;
pub use connection::{
    Database, DatabaseTransaction, Pool, Pools, TransactionFuture, connect_pool, open_pools,
};
#[cfg(feature = "authentication")]
pub use credentials::{SqlAuthId, SqlCredentialStore, TokenId};
pub use db::{Db, scoped};
pub use error::{DatabaseError, Result as DatabaseResult};
pub use event::{DatabaseEvent, MigrationDirection, QueryExecuted, QueryOperation};
pub use nakara_database_macros::{FromQueryResult, Model, create};
pub use observability::QueryObserver;
#[cfg(feature = "http")]
pub use observability::observe_queries_http;
pub use orm::{
    BelongsTo, ColumnTrait, Create, Cursor, FromQueryValue, HasMany, HasManyCount, HasManyThrough,
    HasOne, Hook, JoinedQuery, Loaded, ManyToMany, ManyToManyCount, Model, Model as DatabaseModel,
    ModelHooks, ModelQuery, Original, Page, PageRequest, Paginator, Preload, PreloadExt,
    PreloadFuture, Update,
};
#[cfg(not(any(feature = "sqlite", feature = "postgres", feature = "mysql")))]
compile_error!(
    "nakara-database needs at least one driver feature: `sqlite`, `postgres`, or `mysql`"
);

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use nakara_core::{Container, Setting};
use url::Url;

/// MariaDB uses the MySQL dialect and SQLx driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseDriver {
    Sqlite,
    Postgres,
    Mysql,
    Mariadb,
}

impl DatabaseDriver {
    /// Whether this build includes the SQLx driver for the database.
    pub fn is_compiled(self) -> bool {
        match self {
            Self::Sqlite => cfg!(feature = "sqlite"),
            Self::Postgres => cfg!(feature = "postgres"),
            Self::Mysql | Self::Mariadb => cfg!(feature = "mysql"),
        }
    }

    /// Cargo feature of `nakara-database` that provides this driver.
    pub fn feature(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
            Self::Mysql | Self::Mariadb => "mysql",
        }
    }

    pub fn from_url(url: &str) -> Result<Self, String> {
        if url.starts_with("sqlite:") {
            Ok(Self::Sqlite)
        } else if url.starts_with("postgres://") || url.starts_with("postgresql://") {
            Ok(Self::Postgres)
        } else if url.starts_with("mysql://") {
            Ok(Self::Mysql)
        } else if url.starts_with("mariadb://") {
            Ok(Self::Mariadb)
        } else {
            Err("unsupported url scheme: use sqlite:, postgres://, mysql://, or mariadb://".into())
        }
    }
}

/// TLS policy of a network connection. One vocabulary for every driver; it is
/// translated to the `sslmode` of PostgreSQL or the `ssl-mode` of MySQL and
/// MariaDB. Without a setting the driver default (`prefer`) applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SslMode {
    /// No TLS.
    Disable,
    /// TLS when the server offers it, plain otherwise.
    Prefer,
    /// TLS is mandatory; the certificate is not verified.
    Require,
    /// TLS is mandatory and the server certificate must come from a trusted CA.
    VerifyCa,
    /// `VerifyCa`, and the certificate must match the host name.
    VerifyFull,
}

impl SslMode {
    /// Query parameter and value that select this mode for `driver`.
    fn parameter(self, driver: DatabaseDriver) -> (&'static str, &'static str) {
        if driver == DatabaseDriver::Postgres {
            (
                "sslmode",
                match self {
                    Self::Disable => "disable",
                    Self::Prefer => "prefer",
                    Self::Require => "require",
                    Self::VerifyCa => "verify-ca",
                    Self::VerifyFull => "verify-full",
                },
            )
        } else {
            (
                "ssl-mode",
                match self {
                    Self::Disable => "disabled",
                    Self::Prefer => "preferred",
                    Self::Require => "required",
                    Self::VerifyCa => "verify_ca",
                    Self::VerifyFull => "verify_identity",
                },
            )
        }
    }
}

impl std::str::FromStr for SslMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "disable" => Ok(Self::Disable),
            "prefer" => Ok(Self::Prefer),
            "require" => Ok(Self::Require),
            "verify-ca" => Ok(Self::VerifyCa),
            "verify-full" => Ok(Self::VerifyFull),
            _ => Err("must be disable, prefer, require, verify-ca, or verify-full".into()),
        }
    }
}

/// Validated pool settings of one connection, with the defaults applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PoolSettings {
    pub max_connections: u32,
    pub min_connections: u32,
    pub acquire_timeout: Duration,
    pub idle_timeout: Option<Duration>,
    pub max_lifetime: Option<Duration>,
}

impl std::str::FromStr for DatabaseDriver {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "sqlite" => Ok(Self::Sqlite),
            "postgres" | "postgresql" => Ok(Self::Postgres),
            "mysql" => Ok(Self::Mysql),
            "mariadb" => Ok(Self::Mariadb),
            _ => Err("must be sqlite, postgres, mysql, or mariadb".into()),
        }
    }
}

/// Database settings supplied by the application (`src/config/database.rs`).
/// Data only:
///
/// - `default`: the connection used when none is named, a key of
///   `connections`. Required;
/// - `connections`: connection name to its settings, each with its own
///   driver.
///
/// ```ignore
/// DatabaseConfig::new(env::string("DB_CONNECTION").default("sqlite"))
///     .connection("sqlite", ConnectionConfig::new(DatabaseDriver::Sqlite)
///         .database(env::string("DB_DATABASE")))
///     .connection("pgsql", ConnectionConfig::new(DatabaseDriver::Postgres)
///         .url(env::string("DATABASE_URL"))
///         .host(env::string("DB_HOST"))
///         .username(env::string("DB_USERNAME")))
/// ```
///
/// Validation checks connection names and that `default` is defined, and
/// fully checks the default connection. Other connections are checked when
/// `open` opens them, so the config can list connections whose env
/// variables are not set; such a connection is simply not available.
/// Without a loader the framework uses one SQLite connection, `sqlite`,
/// on `app.db`. Errors never contain secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseConfig {
    pub default: Setting<String>,
    pub connections: BTreeMap<String, ConnectionConfig>,
    /// Calls the listeners registered with `DatabaseProvider::listen` or
    /// `Pool::events` for every `DatabaseEvent`. Off unless set to `true`
    /// (`DB_EVENTS`), so an application that registers no listener pays
    /// nothing and one that registers them must opt in.
    pub events: Setting<bool>,
}

impl DatabaseConfig {
    /// Default connection `default`, with no connections yet.
    pub fn new(default: impl Into<Setting<String>>) -> Self {
        Self {
            default: default.into(),
            connections: BTreeMap::new(),
            events: Setting::Unset,
        }
    }

    /// Turns `DatabaseEvent` delivery on or off. Defaults to off.
    pub fn events(mut self, enabled: impl Into<Setting<bool>>) -> Self {
        self.events = enabled.into();
        self
    }

    /// Whether `DatabaseEvent`s reach listeners.
    pub fn events_enabled(&self) -> Result<bool, String> {
        self.events
            .resolve(false)
            .map_err(|error| error.to_string())
    }

    /// Adds connection `name`. A later connection with the same name
    /// replaces the earlier one.
    pub fn connection(mut self, name: impl Into<String>, config: ConnectionConfig) -> Self {
        self.connections.insert(name.into(), config);
        self
    }

    /// Name and settings of the default connection.
    pub fn default_connection(&self) -> Result<(&str, &ConnectionConfig), String> {
        let name = self.default.required("default")?;
        let config = self
            .connections
            .get(name)
            .ok_or_else(|| format!("default connection `{name}` is not defined in connections"))?;
        Ok((name, config))
    }
}

impl nakara_core::Configuration for DatabaseConfig {
    fn validate(&self) -> Result<(), String> {
        for name in self.connections.keys() {
            if !is_name(name) {
                return Err(format!(
                    "connection name `{name}` must be 1-32 characters of a-z, 0-9, or _"
                ));
            }
        }
        self.events_enabled()?;
        let (name, config) = self.default_connection()?;
        config
            .connection_url()
            .map(|_| ())
            .map_err(|error| format!("connection `{name}`: {error}"))
    }

    /// Connection `sqlite` on the file `app.db` in the working directory.
    fn fallback() -> Option<Self> {
        Some(
            Self::new("sqlite").connection("sqlite", ConnectionConfig::new(DatabaseDriver::Sqlite)),
        )
    }
}

fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Settings of one connection. `driver` is fixed per connection. Set either
/// `url`, or the separate fields (`host`, `port`, `username`, `password`,
/// `database`); never both. A `url` must use the driver's scheme
/// (`mysql://` is also accepted for MariaDB). SQLite only uses `database`
/// (default `app.db`). The framework builds the URL and percent-encodes
/// special characters. Setters take a value or an env reader; a reader for
/// an unset variable leaves the field unset.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectionConfig {
    pub driver: DatabaseDriver,
    pub url: Setting<String>,
    pub host: Setting<String>,
    pub port: Setting<u16>,
    pub username: Setting<String>,
    pub password: Setting<String>,
    pub database: Setting<String>,
    pub max_connections: Setting<u32>,
    pub min_connections: Setting<u32>,
    pub acquire_timeout: Setting<u64>,
    pub idle_timeout: Setting<u64>,
    pub max_lifetime: Setting<u64>,
    pub ssl_mode: Setting<SslMode>,
}

impl std::fmt::Debug for ConnectionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted = |value: &Setting<String>| match value {
            Setting::Value(_) => Setting::Value("[REDACTED]"),
            Setting::Unset => Setting::Unset,
            Setting::Invalid(error) => Setting::Invalid(error.clone()),
        };
        f.debug_struct("ConnectionConfig")
            .field("driver", &self.driver)
            .field("url", &redacted(&self.url))
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &redacted(&self.password))
            .field("database", &self.database)
            .field("max_connections", &self.max_connections)
            .field("min_connections", &self.min_connections)
            .field("acquire_timeout", &self.acquire_timeout)
            .field("idle_timeout", &self.idle_timeout)
            .field("max_lifetime", &self.max_lifetime)
            .field("ssl_mode", &self.ssl_mode)
            .finish()
    }
}

fn get<T>(setting: &Setting<T>) -> Result<Option<&T>, String> {
    setting.get().map_err(|error| error.to_string())
}

/// A SQLite connection with every value unset, so a struct literal can name
/// only the settings it sets: `ConnectionConfig { driver, host, ..Default::default() }`.
impl Default for ConnectionConfig {
    fn default() -> Self {
        Self::new(DatabaseDriver::Sqlite)
    }
}

impl ConnectionConfig {
    pub const DEFAULT_MAX_CONNECTIONS: u32 = 10;
    pub const DEFAULT_MIN_CONNECTIONS: u32 = 0;
    /// Seconds to wait for a free connection before the query fails.
    pub const DEFAULT_ACQUIRE_TIMEOUT: u64 = 30;
    /// Seconds an unused connection is kept before it is closed.
    pub const DEFAULT_IDLE_TIMEOUT: u64 = 600;
    /// Seconds after which a connection is replaced, however busy it is.
    pub const DEFAULT_MAX_LIFETIME: u64 = 1800;

    /// A `driver` connection with every value unset (SQLite: `app.db`; pool
    /// of up to 10 connections, see the `DEFAULT_*` constants).
    pub fn new(driver: DatabaseDriver) -> Self {
        Self {
            driver,
            url: Setting::Unset,
            host: Setting::Unset,
            port: Setting::Unset,
            username: Setting::Unset,
            password: Setting::Unset,
            database: Setting::Unset,
            max_connections: Setting::Unset,
            min_connections: Setting::Unset,
            acquire_timeout: Setting::Unset,
            idle_timeout: Setting::Unset,
            max_lifetime: Setting::Unset,
            ssl_mode: Setting::Unset,
        }
    }

    pub fn driver(&self) -> DatabaseDriver {
        self.driver
    }

    pub fn url(mut self, url: impl Into<Setting<String>>) -> Self {
        self.url = url.into();
        self
    }

    /// Defaults to `127.0.0.1` for network databases.
    pub fn host(mut self, host: impl Into<Setting<String>>) -> Self {
        self.host = host.into();
        self
    }

    /// Defaults to 5432 for PostgreSQL and 3306 for MySQL/MariaDB.
    pub fn port(mut self, port: impl Into<Setting<u16>>) -> Self {
        self.port = port.into();
        self
    }

    pub fn username(mut self, username: impl Into<Setting<String>>) -> Self {
        self.username = username.into();
        self
    }

    pub fn password(mut self, password: impl Into<Setting<String>>) -> Self {
        self.password = password.into();
        self
    }

    /// Database name, or the file path for SQLite (default `app.db`).
    pub fn database(mut self, database: impl Into<Setting<String>>) -> Self {
        self.database = database.into();
        self
    }

    pub fn max_connections(mut self, max: impl Into<Setting<u32>>) -> Self {
        self.max_connections = max.into();
        self
    }

    /// Connections the pool keeps open even when idle. At most
    /// `max_connections`; default 0.
    pub fn min_connections(mut self, min: impl Into<Setting<u32>>) -> Self {
        self.min_connections = min.into();
        self
    }

    /// Seconds a query waits for a free connection before it fails. Must be
    /// greater than zero; default 30.
    pub fn acquire_timeout(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.acquire_timeout = seconds.into();
        self
    }

    /// Seconds an unused connection is kept before it is closed; 0 keeps it
    /// forever. Default 600.
    pub fn idle_timeout(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.idle_timeout = seconds.into();
        self
    }

    /// Seconds after which a connection is closed and replaced; 0 disables
    /// it. Keep it below any server or proxy limit on connection age.
    /// Default 1800.
    pub fn max_lifetime(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.max_lifetime = seconds.into();
        self
    }

    /// TLS policy for PostgreSQL, MySQL, and MariaDB. Cannot be combined with
    /// `url`; put the driver's own parameter in the url instead. SQLite has no
    /// TLS and rejects it.
    pub fn ssl_mode(mut self, mode: impl Into<Setting<SslMode>>) -> Self {
        self.ssl_mode = mode.into();
        self
    }

    pub(crate) fn pool_settings(&self) -> Result<PoolSettings, String> {
        let invalid = |error: nakara_core::env::EnvError| error.to_string();
        let max_connections = self
            .max_connections
            .resolve(Self::DEFAULT_MAX_CONNECTIONS)
            .map_err(invalid)?;
        if max_connections == 0 {
            return Err("max_connections must be greater than zero".into());
        }
        let min_connections = self
            .min_connections
            .resolve(Self::DEFAULT_MIN_CONNECTIONS)
            .map_err(invalid)?;
        if min_connections > max_connections {
            return Err("min_connections must not exceed max_connections".into());
        }
        let acquire_timeout = self
            .acquire_timeout
            .resolve(Self::DEFAULT_ACQUIRE_TIMEOUT)
            .map_err(invalid)?;
        if acquire_timeout == 0 {
            return Err("acquire_timeout must be greater than zero".into());
        }
        let optional = |setting: &Setting<u64>, default: u64| {
            setting
                .resolve(default)
                .map(|seconds| (seconds > 0).then(|| Duration::from_secs(seconds)))
                .map_err(invalid)
        };
        Ok(PoolSettings {
            max_connections,
            min_connections,
            acquire_timeout: Duration::from_secs(acquire_timeout),
            idle_timeout: optional(&self.idle_timeout, Self::DEFAULT_IDLE_TIMEOUT)?,
            max_lifetime: optional(&self.max_lifetime, Self::DEFAULT_MAX_LIFETIME)?,
        })
    }

    /// The SQLx URL, built from `url` or the separate fields.
    pub fn connection_url(&self) -> Result<String, String> {
        self.pool_settings()?;
        let driver = self.driver;
        let host = get(&self.host)?.map(String::as_str);
        let port = get(&self.port)?.copied();
        let username = get(&self.username)?.map(String::as_str);
        let password = get(&self.password)?.map(String::as_str);
        let database = get(&self.database)?.map(String::as_str);
        let ssl_mode = get(&self.ssl_mode)?.copied();
        let separate = host.is_some()
            || port.is_some()
            || username.is_some()
            || password.is_some()
            || database.is_some()
            || ssl_mode.is_some();

        if let Some(url) = get(&self.url)? {
            if separate {
                return Err(
                    "url cannot be combined with host, port, username, password, database, or ssl_mode"
                        .into(),
                );
            }
            let scheme = DatabaseDriver::from_url(url)?;
            let matches = scheme == driver
                || (driver == DatabaseDriver::Mariadb && scheme == DatabaseDriver::Mysql);
            if !matches {
                return Err("url scheme does not match the connection driver".into());
            }
            return Ok(url.clone());
        }

        if driver == DatabaseDriver::Sqlite {
            if ssl_mode.is_some() {
                return Err("SQLite has no TLS; remove ssl_mode".into());
            }
            if host.is_some() || port.is_some() || username.is_some() || password.is_some() {
                return Err(
                    "SQLite only uses database; remove host, port, username, and password".into(),
                );
            }
            let path = database.unwrap_or("app.db");
            if path.trim().is_empty() || path.contains(['?', '#']) {
                return Err("database must be a non-empty SQLite file path without ? or #".into());
            }
            return Ok(format!("sqlite://{path}?mode=rwc"));
        }

        let scheme = match driver {
            DatabaseDriver::Postgres => "postgres",
            DatabaseDriver::Mysql => "mysql",
            DatabaseDriver::Mariadb => "mariadb",
            DatabaseDriver::Sqlite => unreachable!(),
        };
        let host = host.unwrap_or("127.0.0.1");
        let username = username.ok_or("username is required for network databases")?;
        let database = database.ok_or("database is required for network databases")?;
        if username.is_empty() || database.is_empty() || database.contains(['/', '?', '#']) {
            return Err(
                "username and database must be non-empty; database cannot contain /, ?, or #"
                    .into(),
            );
        }
        let port = match port {
            Some(0) => return Err("port must be from 1 to 65535".into()),
            Some(port) => port,
            None if driver == DatabaseDriver::Postgres => 5432,
            None => 3306,
        };
        let mut url = Url::parse(&format!("{scheme}://localhost/"))
            .map_err(|_| "unable to initialize database url")?;
        url.set_host(Some(host)).map_err(|_| "host is invalid")?;
        url.set_port(Some(port)).map_err(|_| "port is invalid")?;
        url.set_username(username)
            .map_err(|_| "username is invalid")?;
        url.set_password(password)
            .map_err(|_| "password is invalid")?;
        url.path_segments_mut()
            .map_err(|_| "database is invalid")?
            .push(database);
        if let Some(mode) = ssl_mode {
            let (key, value) = mode.parameter(driver);
            url.query_pairs_mut().append_pair(key, value);
        }
        Ok(url.to_string())
    }
}

/// Migration/seeder source owned by an application or package. A package
/// keeps its source files in its own crate and exposes one implementation;
/// the application composes it with `DatabaseProvider::source`.
pub trait DatabaseSource: Send + Sync + 'static {
    fn migrations(&self) -> Vec<Box<dyn migration::Migration>> {
        Vec::new()
    }

    fn database_seeders(&self) -> Vec<Box<dyn seeder::DatabaseSeeder>> {
        Vec::new()
    }
}

/// Opens and binds database connections, and owns migration/seeder command
/// registration for the explicitly composed `DatabaseSource`s. No build
/// discovery is required.
#[derive(Default)]
pub struct DatabaseProvider {
    sources: Vec<Arc<dyn DatabaseSource>>,
    listeners: Vec<nakara_core::Listener<DatabaseEvent>>,
}

#[cfg(feature = "validation")]
pub struct DatabaseValidationAdapter;

#[cfg(feature = "validation")]
#[async_trait::async_trait]
impl nakara_validation::ValidationDatabase for DatabaseValidationAdapter {
    async fn exists(
        &self,
        table: &str,
        column: &str,
        value: &nakara_validation::ValidationValue,
        ignore: Option<(&str, &nakara_validation::ValidationValue)>,
    ) -> Result<bool, nakara_validation::ValidationDatabaseError> {
        let mut query = Db::table(table)
            .map_err(|_| nakara_validation::ValidationDatabaseError)?
            .where_eq(column, validation_query_value(value))
            .map_err(|_| nakara_validation::ValidationDatabaseError)?;
        if let Some((column, value)) = ignore {
            query = query
                .where_ne(column, validation_query_value(value))
                .map_err(|_| nakara_validation::ValidationDatabaseError)?;
        }
        query
            .exists()
            .await
            .map_err(|_| nakara_validation::ValidationDatabaseError)
    }
}

#[cfg(feature = "validation")]
fn validation_query_value(value: &nakara_validation::ValidationValue) -> QueryValue {
    match value {
        nakara_validation::ValidationValue::String(value) => value.clone().into(),
        nakara_validation::ValidationValue::I64(value) => (*value).into(),
        nakara_validation::ValidationValue::U32(value) => (*value).into(),
        nakara_validation::ValidationValue::Uuid(value) => (*value).into(),
        nakara_validation::ValidationValue::Ulid(value) => (*value).into(),
    }
}

impl DatabaseProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn source(mut self, source: impl DatabaseSource) -> Self {
        self.sources.push(Arc::new(source));
        self
    }

    /// Registers a listener for the `DatabaseEvent`s of every connection:
    /// each query with its SQL text and duration, transactions, and
    /// migrations. Listeners run in the task that ran the statement, so
    /// keep them short.
    pub fn listen(mut self, listener: impl Fn(&DatabaseEvent) + Send + Sync + 'static) -> Self {
        self.listeners.push(Arc::new(listener));
        self
    }

    fn attach(&self, pools: &Pools) {
        for listener in &self.listeners {
            let listener = listener.clone();
            pools.listen(move |event| listener(event));
        }
    }
}

impl nakara_core::Provider for DatabaseProvider {
    fn name(&self) -> &'static str {
        "database"
    }

    fn init<'a>(
        &'a self,
        mut ctx: nakara_core::InitContext<'a>,
    ) -> nakara_core::ProviderFuture<'a> {
        Box::pin(async move {
            #[cfg(feature = "hash")]
            install_hash(&mut ctx)?;
            if ctx.contains::<Database>() {
                if let Ok(database) = ctx.resolve::<Database>() {
                    database.set_default();
                    for listener in &self.listeners {
                        database.pool().events().listen_arc(listener.clone());
                    }
                    let config = ctx.config::<DatabaseConfig>()?;
                    let events = config
                        .events_enabled()
                        .map_err(nakara_core::FrameworkError::Configuration)?;
                    database.pool().events().set_enabled(events);
                    let mut bindings = Container::new();
                    bindings.bind(task_scopes(&ctx, (*database).clone()));
                    #[cfg(feature = "validation")]
                    bindings.bind(nakara_validation::ValidationDatabaseService(
                        std::sync::Arc::new(DatabaseValidationAdapter),
                    ));
                    #[cfg(feature = "session")]
                    bindings.bind(nakara_session::SessionDatabaseService(std::sync::Arc::new(
                        SqlSessionDatabase::new(
                            (*database).clone(),
                            ctx.resolve::<Pools>().ok().map(|pools| (*pools).clone()),
                        ),
                    )));
                    #[cfg(feature = "cache")]
                    bindings.bind(nakara_cache::CacheDatabaseService(std::sync::Arc::new(
                        SqlCacheDatabase::new(
                            (*database).clone(),
                            ctx.resolve::<Pools>().ok().map(|pools| (*pools).clone()),
                        ),
                    )));
                    #[cfg(feature = "queue")]
                    bindings.bind(nakara_queue::QueueDatabaseService(std::sync::Arc::new(
                        SqlQueueDatabase::new(
                            (*database).clone(),
                            ctx.resolve::<Pools>().ok().map(|pools| (*pools).clone()),
                        ),
                    )));
                    ctx.extend(&bindings);
                }
                return Ok(());
            }
            let config = ctx.config::<DatabaseConfig>()?;
            let pools = open_pools(&config).await.map_err(|error| {
                nakara_core::FrameworkError::Startup(format!("database builder: {error}"))
            })?;
            self.attach(&pools);
            let database = Database::new(pools.default_pool().clone());
            database.set_default();
            let mut bindings = Container::new();
            bindings.bind(task_scopes(&ctx, database.clone()));
            #[cfg(feature = "session")]
            bindings.bind(nakara_session::SessionDatabaseService(std::sync::Arc::new(
                SqlSessionDatabase::new(database.clone(), Some(pools.clone())),
            )));
            #[cfg(feature = "cache")]
            bindings.bind(nakara_cache::CacheDatabaseService(std::sync::Arc::new(
                SqlCacheDatabase::new(database.clone(), Some(pools.clone())),
            )));
            #[cfg(feature = "queue")]
            bindings.bind(nakara_queue::QueueDatabaseService(std::sync::Arc::new(
                SqlQueueDatabase::new(database.clone(), Some(pools.clone())),
            )));
            bindings.bind(pools);
            bindings.bind(database);
            #[cfg(feature = "validation")]
            bindings.bind(nakara_validation::ValidationDatabaseService(
                std::sync::Arc::new(DatabaseValidationAdapter),
            ));
            ctx.extend(&bindings);
            Ok(())
        })
    }

    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        if self.sources.is_empty() {
            return Vec::new();
        }
        let migration_sources = self.sources.clone();
        let database_seeder_sources = self.sources.clone();
        commands::database_commands(
            move || {
                let migrations = migration_sources
                    .iter()
                    .flat_map(|source| source.migrations())
                    .collect();
                migration::Migrator::sorted(migrations)
            },
            move || {
                database_seeder_sources
                    .iter()
                    .flat_map(|source| source.database_seeders())
                    .collect()
            },
        )
    }
}

/// Makes `database` the default connection of every task a runner wraps with
/// `Container::scoped`. `DatabaseProvider` registers it; register it yourself
/// when you build a container by hand, for example in tests:
///
/// ```ignore
/// container.bind(TaskScopes::new().with(DatabaseScope::new(database)));
/// ```
pub struct DatabaseScope(Database);

impl DatabaseScope {
    pub fn new(database: Database) -> Self {
        Self(database)
    }
}

impl nakara_core::TaskScope for DatabaseScope {
    fn enter<'a>(&'a self, work: nakara_core::ScopedFuture<'a>) -> nakara_core::ScopedFuture<'a> {
        Box::pin(self.0.scope(work))
    }
}

/// Registers the hasher for `#[column(hashed)]` fields: the container's `Hash`
/// when one is bound, else one built from `HashConfig`. A hasher that cannot
/// be built only warns, so applications without hashed columns still start;
/// saving a hashed column then fails with a clear error.
#[cfg(feature = "hash")]
fn install_hash(ctx: &mut nakara_core::InitContext<'_>) -> nakara_core::Result<()> {
    if let Some(hash) = ctx.get::<nakara_hash::Hash>() {
        set_default_hash((*hash).clone());
        return Ok(());
    }
    let config = ctx.config::<nakara_hash::HashConfig>()?;
    match nakara_hash::Hash::from_config(&config) {
        Ok(hash) => {
            set_default_hash(hash.clone());
            ctx.bind(hash);
        }
        Err(error) => tracing::warn!(%error, "no default hasher for `hashed` columns"),
    }
    Ok(())
}

/// Registers the hasher for `#[column(hashed)]` fields from `HashConfig`, for
/// commands such as `db:seed` that run without providers. Like `install_hash`,
/// a hasher that cannot be built only warns.
#[cfg(feature = "hash")]
pub(crate) fn install_hash_from(app: &nakara_core::Application) {
    let hash = app
        .config::<nakara_hash::HashConfig>()
        .map_err(|error| error.to_string())
        .and_then(|config| {
            nakara_hash::Hash::from_config(&config).map_err(|error| error.to_string())
        });
    match hash {
        Ok(hash) => set_default_hash(hash),
        Err(error) => tracing::warn!(%error, "no default hasher for `hashed` columns"),
    }
}

/// The container's scopes plus the database scope.
fn task_scopes(ctx: &nakara_core::InitContext<'_>, database: Database) -> nakara_core::TaskScopes {
    ctx.get::<nakara_core::TaskScopes>()
        .map(|scopes| (*scopes).clone())
        .unwrap_or_default()
        .with(DatabaseScope::new(database))
}

pub mod prelude {
    pub use crate::{
        Conditions, ConnectionConfig, Database, DatabaseConfig, DatabaseDriver, DatabaseProvider,
        DatabaseSource, Db, Pools, QueryChain,
    };
}
#[cfg(test)]
#[path = "../tests/unit/query.rs"]
mod query_tests;
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;

/// Items the `#[derive(Model)]` expansion calls. Not part of the public API.
#[doc(hidden)]
pub mod __private {
    use chrono::{DateTime, NaiveDateTime, Utc};

    /// The value an `auto_create` / `auto_update` field takes on save.
    pub trait AutoNow {
        fn auto_now() -> Self;
    }

    /// Hashes a `#[column(hashed)]` value unless it is already an encoded hash.
    pub async fn hash_in_place(value: &mut String) -> crate::DatabaseResult<()> {
        #[cfg(feature = "hash")]
        {
            crate::hashing::hash_value(value).await
        }
        #[cfg(not(feature = "hash"))]
        {
            let _ = value;
            Err(crate::DatabaseError::Unsupported(
                "`#[column(hashed)]` needs the `hash` feature".into(),
            ))
        }
    }

    pub async fn hash_in_place_option(value: &mut Option<String>) -> crate::DatabaseResult<()> {
        match value {
            Some(value) => hash_in_place(value).await,
            None => Ok(()),
        }
    }

    pub fn is_plain(value: &str) -> bool {
        #[cfg(feature = "hash")]
        {
            crate::hashing::is_plain(value)
        }
        #[cfg(not(feature = "hash"))]
        {
            let _ = value;
            true
        }
    }

    pub fn is_plain_option(value: &Option<String>) -> bool {
        value.as_deref().is_some_and(is_plain)
    }

    /// Generates a UUID v7 primary key for `#[model(primary_key_type = "uuid")]`.
    pub fn new_uuid() -> uuid::Uuid {
        uuid::Uuid::now_v7()
    }

    /// Generates a ULID primary key for `#[model(primary_key_type = "ulid")]`.
    pub fn new_ulid() -> ulid::Ulid {
        ulid::Ulid::new()
    }

    impl AutoNow for DateTime<Utc> {
        fn auto_now() -> Self {
            Utc::now()
        }
    }

    impl AutoNow for NaiveDateTime {
        fn auto_now() -> Self {
            Utc::now().naive_utc()
        }
    }

    /// Unix seconds.
    impl AutoNow for i64 {
        fn auto_now() -> Self {
            Utc::now().timestamp()
        }
    }

    impl<T: AutoNow> AutoNow for Option<T> {
        fn auto_now() -> Self {
            Some(T::auto_now())
        }
    }
}
