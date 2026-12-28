//! Named Redis connections:
//!
//! - `RedisConfig` (`src/config/redis.rs`): the `default` connection name
//!   and named `connections`;
//! - `RedisProvider` opens them and binds one `redis::Client` per connection
//!   in the container: the default unnamed, every connection by name.
//!
//! Crates that use Redis (session, cache) look up a `redis::Client` in the
//! container, by name or the unnamed default, so they depend on the `redis`
//! library only, never on this crate. An application can also bind clients
//! itself and leave this crate out.

use std::collections::BTreeMap;
use std::fmt;

use nakara_core::{
    Container, ExecutionMode, FrameworkError, InitContext, NamedResourceError, Provider,
    ProviderFuture, Setting,
};

pub use redis;

/// Redis settings supplied by the application. Data only:
///
/// - `default`: the connection used when none is named, a key of
///   `connections`. Required;
/// - `connections`: connection name to its settings.
///
/// ```ignore
/// RedisConfig::new("default")
///     .connection("default", RedisConnectionConfig::new()
///         .host(env::string("REDIS_HOST"))
///         .port(env::parse("REDIS_PORT")))
/// ```
///
/// Every connection is checked when the config is loaded; all values have
/// defaults (`127.0.0.1:6379`, database 0), so a connection is always
/// complete. Errors never contain secrets. Without a registered loader, the
/// config is one connection named `default` with those defaults. Register a
/// loader to read host, password, or more connections from the environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedisConfig {
    pub default: Setting<String>,
    pub connections: BTreeMap<String, RedisConnectionConfig>,
}

impl RedisConfig {
    /// Default connection `default`, with no connections yet.
    pub fn new(default: impl Into<Setting<String>>) -> Self {
        Self {
            default: default.into(),
            connections: BTreeMap::new(),
        }
    }

    /// Adds connection `name`. A later connection with the same name
    /// replaces the earlier one.
    pub fn connection(mut self, name: impl Into<String>, config: RedisConnectionConfig) -> Self {
        self.connections.insert(name.into(), config);
        self
    }

    /// Name of the default connection.
    pub fn default_name(&self) -> Result<&str, String> {
        let name = self.default.required("default")?;
        if !self.connections.contains_key(name) {
            return Err(format!(
                "default connection `{name}` is not defined in connections"
            ));
        }
        Ok(name)
    }
}

impl nakara_core::Configuration for RedisConfig {
    /// One connection, `default`, at `redis://127.0.0.1:6379/0`. It applies
    /// when the application registers no loader.
    fn fallback() -> Option<Self> {
        Some(Self::new("default").connection("default", RedisConnectionConfig::new()))
    }

    fn validate(&self) -> Result<(), String> {
        for (name, connection) in &self.connections {
            if !is_name(name) {
                return Err(format!(
                    "connection name `{name}` must be 1-32 characters of a-z, 0-9, or _"
                ));
            }
            connection
                .url_string()
                .map_err(|error| format!("connection `{name}`: {error}"))?;
        }
        self.default_name().map(|_| ())
    }
}

fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Settings of one Redis connection: either `url` (`redis://`, or
/// `rediss://` for TLS) or the separate fields, never both.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RedisConnectionConfig {
    pub url: Setting<String>,
    pub host: Setting<String>,
    pub port: Setting<u16>,
    pub username: Setting<String>,
    pub password: Setting<String>,
    pub database: Setting<u32>,
}

impl fmt::Debug for RedisConnectionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted = |value: &Setting<String>| match value {
            Setting::Value(_) => "[REDACTED]",
            Setting::Unset => "Unset",
            Setting::Invalid(_) => "Invalid",
        };
        f.debug_struct("RedisConnectionConfig")
            .field("url", &redacted(&self.url))
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &redacted(&self.password))
            .field("database", &self.database)
            .finish()
    }
}

fn get<T>(setting: &Setting<T>) -> Result<Option<&T>, String> {
    setting.get().map_err(|error| error.to_string())
}

impl RedisConnectionConfig {
    pub const DEFAULT_HOST: &'static str = "127.0.0.1";
    pub const DEFAULT_PORT: u16 = 6379;

    /// Every value unset: `redis://127.0.0.1:6379/0`.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn url(mut self, url: impl Into<Setting<String>>) -> Self {
        self.url = url.into();
        self
    }

    pub fn host(mut self, host: impl Into<Setting<String>>) -> Self {
        self.host = host.into();
        self
    }

    pub fn port(mut self, port: impl Into<Setting<u16>>) -> Self {
        self.port = port.into();
        self
    }

    /// Redis 6 ACL user; needs `password`.
    pub fn username(mut self, username: impl Into<Setting<String>>) -> Self {
        self.username = username.into();
        self
    }

    pub fn password(mut self, password: impl Into<Setting<String>>) -> Self {
        self.password = password.into();
        self
    }

    /// Logical database number (default 0).
    pub fn database(mut self, database: impl Into<Setting<u32>>) -> Self {
        self.database = database.into();
        self
    }

    /// The URL passed to the `redis` client.
    fn url_string(&self) -> Result<String, String> {
        let host = get(&self.host)?;
        let port = get(&self.port)?.copied();
        let username = get(&self.username)?;
        let password = get(&self.password)?;
        let database = get(&self.database)?.copied();
        if let Some(url) = get(&self.url)? {
            if host.is_some()
                || port.is_some()
                || username.is_some()
                || password.is_some()
                || database.is_some()
            {
                return Err(
                    "url cannot be combined with host, port, username, password, or database"
                        .into(),
                );
            }
            if !(url.starts_with("redis://") || url.starts_with("rediss://")) {
                return Err("url must start with redis:// or rediss://".into());
            }
            return Ok(url.clone());
        }
        let host = host.map_or(Self::DEFAULT_HOST, String::as_str);
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
        {
            return Err("host must be a host name or IP address".into());
        }
        if port == Some(0) {
            return Err("port must be from 1 to 65535".into());
        }
        if username.is_some() && password.is_none() {
            return Err("username needs a password".into());
        }
        let auth = match (username, password) {
            (Some(user), Some(password)) => format!("{}:{}@", encode(user), encode(password)),
            (None, Some(password)) => format!(":{}@", encode(password)),
            _ => String::new(),
        };
        Ok(format!(
            "redis://{auth}{host}:{}/{}",
            port.unwrap_or(Self::DEFAULT_PORT),
            database.unwrap_or(0)
        ))
    }

    /// A client for this connection. Parses the settings only; nothing
    /// connects until the first command.
    pub fn client(&self) -> Result<redis::Client, String> {
        let url = self.url_string()?;
        // The redis error may echo the URL; keep secrets out of messages.
        redis::Client::open(url).map_err(|_| "invalid redis connection settings".into())
    }
}

/// Percent-encodes a URL user-info component.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The clients of a `RedisConfig`. Built by `open`.
#[derive(Clone, Debug)]
pub struct RedisConnections {
    default: String,
    clients: BTreeMap<String, redis::Client>,
}

impl RedisConnections {
    pub fn default_name(&self) -> &str {
        &self.default
    }

    pub fn default_client(&self) -> &redis::Client {
        &self.clients[&self.default]
    }

    pub fn get(&self, name: &str) -> Option<&redis::Client> {
        self.clients.get(name)
    }

    /// Client `name`, or a typed unknown-name error.
    pub fn connection(
        &self,
        name: &str,
    ) -> std::result::Result<&redis::Client, NamedResourceError> {
        self.get(name)
            .ok_or_else(|| NamedResourceError::not_defined("Redis connection", name))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.clients.keys().map(String::as_str)
    }

    /// Sends `PING` on connection `name`, for health checks.
    pub async fn ping(&self, name: &str) -> Result<(), String> {
        let client = self.connection(name).map_err(|error| error.to_string())?;
        let mut connection = client
            .get_multiplexed_async_connection()
            .await
            .map_err(|error| format!("redis connection `{name}`: {}", error.kind_name()))?;
        redis::cmd("PING")
            .query_async::<String>(&mut connection)
            .await
            .map(|_| ())
            .map_err(|error| format!("redis connection `{name}`: {}", error.kind_name()))
    }

    /// Binds the default client as the unnamed `redis::Client`, every
    /// client under its name (`container.get_named::<redis::Client>("cache")`),
    /// and `self`.
    pub fn bind(self, container: &mut Container) {
        container.bind(self.default_client().clone());
        for (name, client) in &self.clients {
            container.bind_named(name.clone(), client.clone());
        }
        container.bind(self);
    }
}

trait KindName {
    fn kind_name(&self) -> &'static str;
}

impl KindName for redis::RedisError {
    /// The error category without its detail, which may contain the URL.
    fn kind_name(&self) -> &'static str {
        if self.is_connection_refusal() {
            "connection refused"
        } else if self.is_timeout() {
            "timed out"
        } else if self.is_io_error() {
            "I/O error"
        } else {
            "command failed"
        }
    }
}

/// Builds a client per connection of `config`. Nothing connects yet: a
/// client opens its connection on first use, so an unreachable Redis fails
/// the request that needs it, not the start of the process. Use
/// `RedisConnections::ping` to check at startup.
pub fn open(config: &RedisConfig) -> Result<RedisConnections, String> {
    use nakara_core::Configuration;
    config.validate()?;
    let mut clients = BTreeMap::new();
    for (name, connection) in &config.connections {
        let client = connection
            .client()
            .map_err(|error| format!("connection `{name}`: {error}"))?;
        clients.insert(name.clone(), client);
    }
    Ok(RedisConnections {
        default: config.default_name()?.to_owned(),
        clients,
    })
}

/// Opens the application's `RedisConfig` in `init` and binds its clients,
/// before any module registers, so `SessionProvider` and `CacheProvider` find
/// them. Runs in every mode (HTTP, console, worker). List it in
/// `providers/mod.rs`.
pub struct RedisProvider;

impl Provider for RedisProvider {
    fn name(&self) -> &'static str {
        "redis"
    }

    fn modes(&self) -> &'static [ExecutionMode] {
        &[
            ExecutionMode::Http,
            ExecutionMode::Console,
            ExecutionMode::Worker,
            ExecutionMode::Scheduler,
        ]
    }

    fn init<'a>(&'a self, mut ctx: InitContext<'a>) -> ProviderFuture<'a> {
        Box::pin(async move {
            let config = ctx.config::<RedisConfig>()?;
            let connections = open(&config)
                .map_err(|error| FrameworkError::Configuration(format!("redis: {error}")))?;
            let mut container = Container::new();
            connections.bind(&mut container);
            ctx.extend(&container);
            Ok(())
        })
    }
}

pub mod prelude {
    pub use crate::{RedisConfig, RedisConnectionConfig, RedisConnections, RedisProvider, open};
}
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
