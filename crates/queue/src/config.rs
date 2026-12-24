use std::{collections::BTreeMap, time::Duration};

use nakara_core::Setting;

/// Queue settings supplied by the application (`src/config/queue.rs`).
/// Data only:
///
/// - `default`: the connection used when none is named, a key of
///   `connections`. Required;
/// - `connections`: connection name to its driver and settings;
/// - `job_timeout` and `poll_interval`, shared by every connection.
///
/// ```ignore
/// QueueConfig::new(env::string("QUEUE_CONNECTION").default("redis"))
///     .job_timeout_secs(env::parse("QUEUE_JOB_TIMEOUT"))
///     .connection("redis", RedisQueueConfig::new().namespace(env::string("QUEUE_NAMESPACE")))
///     .connection("sync", QueueConnectionConfig::Memory)
/// ```
///
/// Validated when loaded; there is no fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueueConfig {
    pub default: Setting<String>,
    pub connections: BTreeMap<String, QueueConnectionConfig>,
    pub job_timeout: Setting<Duration>,
    pub poll_interval: Setting<Duration>,
    /// Calls the listeners registered with `QueueProvider::listen` for every
    /// `JobEvent`. Off unless set to `true` (`QUEUE_EVENTS`).
    pub events: Setting<bool>,
}

/// Worker settings with defaults filled in and checked.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkerSettings {
    pub job_timeout: Duration,
    pub poll_interval: Duration,
}

impl QueueConfig {
    pub const DEFAULT_JOB_TIMEOUT: Duration = Duration::from_secs(60);
    pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(500);

    /// Default connection `default`, with no connections yet.
    pub fn new(default: impl Into<Setting<String>>) -> Self {
        Self {
            default: default.into(),
            connections: BTreeMap::new(),
            job_timeout: Setting::Unset,
            poll_interval: Setting::Unset,
            events: Setting::Unset,
        }
    }

    /// Turns `JobEvent` delivery on or off. Defaults to off.
    pub fn events(mut self, enabled: impl Into<Setting<bool>>) -> Self {
        self.events = enabled.into();
        self
    }

    /// Whether `JobEvent`s reach listeners.
    pub fn events_enabled(&self) -> Result<bool, String> {
        self.events
            .resolve(false)
            .map_err(|error| format!("events: {error}"))
    }

    /// Adds connection `name`. A later one with the same name replaces it.
    pub fn connection(
        mut self,
        name: impl Into<String>,
        config: impl Into<QueueConnectionConfig>,
    ) -> Self {
        self.connections.insert(name.into(), config.into());
        self
    }

    /// Maximum run time per job attempt. Longer attempts are cancelled and retried.
    pub fn job_timeout(mut self, timeout: impl Into<Setting<Duration>>) -> Self {
        self.job_timeout = timeout.into();
        self
    }

    /// `job_timeout` in whole seconds, for env variables.
    pub fn job_timeout_secs(self, seconds: impl Into<Setting<u64>>) -> Self {
        self.job_timeout(seconds.into().map(Duration::from_secs))
    }

    /// Wait between polls while the queue is empty.
    pub fn poll_interval(mut self, interval: impl Into<Setting<Duration>>) -> Self {
        self.poll_interval = interval.into();
        self
    }

    pub fn default_name(&self) -> Result<&str, String> {
        let name = self.default.required("default")?;
        if !self.connections.contains_key(name) {
            return Err(format!(
                "default connection `{name}` is not defined in connections"
            ));
        }
        Ok(name)
    }

    pub(crate) fn worker_settings(&self) -> Result<WorkerSettings, String> {
        let env = |error: nakara_core::env::EnvError| error.to_string();
        let settings = WorkerSettings {
            job_timeout: self
                .job_timeout
                .resolve(Self::DEFAULT_JOB_TIMEOUT)
                .map_err(env)?,
            poll_interval: self
                .poll_interval
                .resolve(Self::DEFAULT_POLL_INTERVAL)
                .map_err(env)?,
        };
        if settings.job_timeout.is_zero() {
            return Err("job_timeout must be greater than zero".into());
        }
        if settings.poll_interval.is_zero() {
            return Err("poll_interval must be greater than zero".into());
        }
        Ok(settings)
    }
}

impl nakara_core::Configuration for QueueConfig {
    fn validate(&self) -> Result<(), String> {
        self.worker_settings()?;
        self.events_enabled()?;
        for (name, connection) in &self.connections {
            if !is_name(name) {
                return Err(format!(
                    "connection name `{name}` must be 1-32 characters of a-z, 0-9, or _"
                ));
            }
            connection
                .validate()
                .map_err(|error| format!("connection `{name}`: {error}"))?;
        }
        self.default_name().map(|_| ())
    }
}

/// One entry of `QueueConfig::connections`: its driver and settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueConnectionConfig {
    /// In-process queue, lost on restart and invisible to other processes.
    /// For tests, and for dispatching and working in the same process.
    Memory,
    /// A Redis connection (`RedisQueue`, with the `redis` feature).
    Redis(RedisQueueConfig),
    /// A table in the application's database (`DatabaseQueue`).
    Database(DatabaseQueueConfig),
    /// A kind registered with `QueueProvider::extend`, for example `sqs`.
    Custom(String),
}

const BUILT_IN: [&str; 3] = ["sync", "redis", "database"];

impl QueueConnectionConfig {
    pub fn kind(&self) -> &str {
        match self {
            Self::Memory => "sync",
            Self::Redis(_) => "redis",
            Self::Database(_) => "database",
            Self::Custom(kind) => kind,
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Memory => Ok(()),
            Self::Redis(config) => {
                config.connection_name()?;
                config.namespace_name().map(|_| ())
            }
            Self::Database(config) => {
                config.connection_name()?;
                config.table_name().map(|_| ())
            }
            Self::Custom(kind) => {
                if !is_name(kind) || BUILT_IN.contains(&kind.as_str()) {
                    return Err(format!(
                        "custom kind `{kind}` must be a valid name other than sync, redis, or database"
                    ));
                }
                Ok(())
            }
        }
    }
}

impl From<RedisQueueConfig> for QueueConnectionConfig {
    fn from(config: RedisQueueConfig) -> Self {
        Self::Redis(config)
    }
}

impl From<DatabaseQueueConfig> for QueueConnectionConfig {
    fn from(config: DatabaseQueueConfig) -> Self {
        Self::Database(config)
    }
}

/// Settings of a `database` queue connection: one row per job in `table`
/// (see `make:queue-table` for the columns). The table belongs to this
/// connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DatabaseQueueConfig {
    pub connection: Setting<String>,
    pub table: Setting<String>,
}

impl DatabaseQueueConfig {
    pub const DEFAULT_TABLE: &'static str = "jobs";

    pub fn new() -> Self {
        Self::default()
    }

    /// Name of the database connection. Unset means the default connection.
    pub fn connection(mut self, connection: impl Into<Setting<String>>) -> Self {
        self.connection = connection.into();
        self
    }

    /// A plain identifier (a-z, 0-9, `_`). Defaults to `jobs`.
    pub fn table(mut self, table: impl Into<Setting<String>>) -> Self {
        self.table = table.into();
        self
    }

    pub fn connection_name(&self) -> Result<Option<&str>, String> {
        let name = self
            .connection
            .get()
            .map_err(|error| error.to_string())?
            .map(String::as_str);
        if let Some(name) = name
            && !is_identifier(name)
        {
            return Err("connection must be 1-64 characters of a-z, 0-9, or _".into());
        }
        Ok(name)
    }

    pub fn table_name(&self) -> Result<String, String> {
        let table = self
            .table
            .resolve(Self::DEFAULT_TABLE.into())
            .map_err(|error| error.to_string())?;
        if !is_identifier(&table) {
            return Err(
                "table must be 1-64 characters of a-z, 0-9, or _, not starting with a digit".into(),
            );
        }
        Ok(table)
    }
}

fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.as_bytes()[0].is_ascii_digit()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Settings of a `redis` queue connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedisQueueConfig {
    pub connection: Setting<String>,
    pub namespace: Setting<String>,
}

impl RedisQueueConfig {
    /// Same prefix as before connections existed, so queued jobs survive
    /// the upgrade.
    pub const DEFAULT_NAMESPACE: &'static str = "nakara";

    pub fn new() -> Self {
        Self::default()
    }

    /// Name of the Redis connection. Unset means the default connection.
    /// Looked up in the container as a named `redis::Client`, so this crate
    /// needs no Redis module.
    pub fn connection(mut self, connection: impl Into<Setting<String>>) -> Self {
        self.connection = connection.into();
        self
    }

    /// Prefix of every Redis key of this queue. Defaults to `nakara`.
    pub fn namespace(mut self, namespace: impl Into<Setting<String>>) -> Self {
        self.namespace = namespace.into();
        self
    }

    pub fn connection_name(&self) -> Result<Option<&str>, String> {
        let name = self
            .connection
            .get()
            .map_err(|error| error.to_string())?
            .map(String::as_str);
        if let Some(name) = name
            && !is_name(name)
        {
            return Err("connection must be 1-32 characters of a-z, 0-9, or _".into());
        }
        Ok(name)
    }

    pub fn namespace_name(&self) -> Result<String, String> {
        let namespace = self
            .namespace
            .resolve(Self::DEFAULT_NAMESPACE.into())
            .map_err(|error| error.to_string())?;
        if namespace.is_empty() || !namespace.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("namespace must be non-empty printable ASCII without spaces".into());
        }
        Ok(namespace)
    }
}

fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
