use std::{collections::BTreeMap, path::PathBuf};

use nakara_core::Setting;

/// Cache settings supplied by the application (`src/config/cache.rs`).
/// Data only:
///
/// - `default`: the store used when none is named, a key of `stores`.
///   Required;
/// - `stores`: store name to its own settings.
///
/// ```ignore
/// CacheConfig::new(env::string("CACHE_STORE").default("file"))
///     .store("array", CacheStoreConfig::Memory)
///     .store("file", FileStoreConfig::new().path(env::string("CACHE_PATH")))
///     .store("redis", RedisStoreConfig::new().connection(env::string("CACHE_REDIS_CONNECTION")))
/// ```
///
/// Validated when loaded; there is no fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheConfig {
    pub default: Setting<String>,
    pub stores: BTreeMap<String, CacheStoreConfig>,
}

impl CacheConfig {
    /// Default store `default`, with no stores yet.
    pub fn new(default: impl Into<Setting<String>>) -> Self {
        Self {
            default: default.into(),
            stores: BTreeMap::new(),
        }
    }

    /// Adds store `name`. A later store with the same name replaces it.
    pub fn store(mut self, name: impl Into<String>, config: impl Into<CacheStoreConfig>) -> Self {
        self.stores.insert(name.into(), config.into());
        self
    }

    pub fn default_name(&self) -> Result<&str, String> {
        let name = self.default.required("default")?;
        if !self.stores.contains_key(name) {
            return Err(format!("default store `{name}` is not defined in stores"));
        }
        Ok(name)
    }
}

impl nakara_core::Configuration for CacheConfig {
    fn validate(&self) -> Result<(), String> {
        for (name, store) in &self.stores {
            if !is_name(name) {
                return Err(format!(
                    "store name `{name}` must be 1-32 characters of a-z, 0-9, or _"
                ));
            }
            store
                .validate()
                .map_err(|error| format!("store `{name}`: {error}"))?;
        }
        self.default_name().map(|_| ())
    }
}

/// One entry of `CacheConfig::stores`: which kind of store and its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheStoreConfig {
    /// In-process map, per process and lost on restart.
    Memory,
    /// One file per key in a directory.
    File(FileStoreConfig),
    /// A Redis connection (`RedisCache`, with the `redis` feature).
    Redis(RedisStoreConfig),
    /// A table in the application's database (`DatabaseCache`).
    Database(DatabaseStoreConfig),
    /// A kind registered with `CacheModule::extend`, for example `memcached`.
    Custom(String),
}

const BUILT_IN: [&str; 4] = ["array", "database", "file", "redis"];

impl CacheStoreConfig {
    pub fn kind(&self) -> &str {
        match self {
            Self::Memory => "array",
            Self::File(_) => "file",
            Self::Redis(_) => "redis",
            Self::Database(_) => "database",
            Self::Custom(kind) => kind,
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Memory => Ok(()),
            Self::File(config) => config.directory().map(|_| ()),
            Self::Redis(config) => {
                config.connection_name()?;
                config.key_prefix().map(|_| ())
            }
            Self::Database(config) => {
                config.connection_name()?;
                config.table_name().map(|_| ())
            }
            Self::Custom(kind) => {
                if !is_name(kind) || BUILT_IN.contains(&kind.as_str()) {
                    return Err(format!(
                        "custom kind `{kind}` must be a valid name other than array, database, file, or redis"
                    ));
                }
                Ok(())
            }
        }
    }
}

impl From<FileStoreConfig> for CacheStoreConfig {
    fn from(config: FileStoreConfig) -> Self {
        Self::File(config)
    }
}

impl From<DatabaseStoreConfig> for CacheStoreConfig {
    fn from(config: DatabaseStoreConfig) -> Self {
        Self::Database(config)
    }
}

impl From<RedisStoreConfig> for CacheStoreConfig {
    fn from(config: RedisStoreConfig) -> Self {
        Self::Redis(config)
    }
}

fn env(error: nakara_core::env::EnvError) -> String {
    error.to_string()
}

/// Settings of a `file` store: one file per key under `path`, named by the
/// SHA-256 hash of the key. Expired files are deleted when read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileStoreConfig {
    path: Setting<String>,
}

impl FileStoreConfig {
    pub const DEFAULT_PATH: &'static str = "storage/cache";

    pub fn new() -> Self {
        Self::default()
    }

    /// Defaults to `storage/cache`.
    pub fn path(mut self, path: impl Into<Setting<String>>) -> Self {
        self.path = path.into();
        self
    }

    pub fn directory(&self) -> Result<PathBuf, String> {
        let path = self.path.resolve(Self::DEFAULT_PATH.into()).map_err(env)?;
        if path.trim().is_empty() {
            return Err("path must not be empty".into());
        }
        Ok(path.into())
    }
}

/// Settings of a `redis` store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedisStoreConfig {
    connection: Setting<String>,
    prefix: Setting<String>,
}

impl RedisStoreConfig {
    pub const DEFAULT_PREFIX: &'static str = "nakara_cache:";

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

    /// Key prefix, so the cache can share a Redis database with other data.
    /// Defaults to `nakara_cache:`.
    pub fn prefix(mut self, prefix: impl Into<Setting<String>>) -> Self {
        self.prefix = prefix.into();
        self
    }

    pub fn connection_name(&self) -> Result<Option<&str>, String> {
        let name = self.connection.get().map_err(env)?.map(String::as_str);
        if let Some(name) = name {
            if !is_name(name) {
                return Err("connection must be 1-32 characters of a-z, 0-9, or _".into());
            }
        }
        Ok(name)
    }

    pub fn key_prefix(&self) -> Result<String, String> {
        let prefix = self
            .prefix
            .resolve(Self::DEFAULT_PREFIX.into())
            .map_err(env)?;
        if prefix.is_empty() || !prefix.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("prefix must be non-empty printable ASCII without spaces".into());
        }
        Ok(prefix)
    }
}

/// Settings of a `database` store: one row per key in `table` (`key`
/// `CHAR(64)` primary key, the SHA-256 hex of the cache key; `value` `TEXT`,
/// base64; `expires_at` `BIGINT`, Unix milliseconds). The table belongs to
/// this store, because `clear` removes every row of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DatabaseStoreConfig {
    connection: Setting<String>,
    table: Setting<String>,
}

impl DatabaseStoreConfig {
    pub const DEFAULT_TABLE: &'static str = "cache";

    pub fn new() -> Self {
        Self::default()
    }

    /// Name of the database connection. Unset means the default connection.
    pub fn connection(mut self, connection: impl Into<Setting<String>>) -> Self {
        self.connection = connection.into();
        self
    }

    /// A plain identifier (a-z, 0-9, `_`). Defaults to `cache`.
    pub fn table(mut self, table: impl Into<Setting<String>>) -> Self {
        self.table = table.into();
        self
    }

    pub fn connection_name(&self) -> Result<Option<&str>, String> {
        let name = self.connection.get().map_err(env)?.map(String::as_str);
        if let Some(name) = name {
            if !is_identifier(name) {
                return Err("connection must be 1-64 characters of a-z, 0-9, or _".into());
            }
        }
        Ok(name)
    }

    pub fn table_name(&self) -> Result<String, String> {
        let table = self
            .table
            .resolve(Self::DEFAULT_TABLE.into())
            .map_err(env)?;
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
