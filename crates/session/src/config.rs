use std::{collections::BTreeMap, fmt, path::PathBuf, str::FromStr};

use nakara_core::Setting;

/// Session settings supplied by the application (`src/config/session.rs`).
/// Data only:
///
/// - `driver`: the driver in use, a key of `drivers`. Required;
/// - `drivers`: driver name to its own settings (table, path, key, ...);
/// - the rest (lifetime and cookie attributes) applies to every driver.
///
/// ```ignore
/// SessionConfig::new(env::string("SESSION_DRIVER").default("database"))
///     .lifetime_seconds(env::parse("SESSION_LIFETIME"))
///     .secure(env::parse("SESSION_COOKIE_SECURE"))
///     .driver("database", DatabaseDriverConfig::new().table(env::string("SESSION_TABLE")))
///     .driver("file", FileDriverConfig::new().path(env::string("SESSION_FILES_PATH")).fsync(env::parse("SESSION_FILES_FSYNC")))
///     .driver("cookie", CookieDriverConfig::new().key(env::string("SESSION_KEY")))
/// ```
///
/// Built-in driver kinds are `database` and `redis` (features of the same
/// name), `file`, `cookie`, and `array` (in-process). A `Custom` kind gets its store from a factory
/// registered with `SessionProvider::extend`. Unset values use
/// the `DEFAULT_*` constants of their config type. The cookie is always
/// `HttpOnly`. Validated when loaded; there is no fallback.
///
/// A session ends when it has been idle for `lifetime_seconds` or has existed
/// for `absolute_lifetime_seconds`, whichever comes first (OWASP idle and
/// absolute timeouts). Login starts the absolute lifetime over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionConfig {
    pub driver: Setting<String>,
    pub drivers: BTreeMap<String, SessionDriverConfig>,
    pub lifetime_seconds: Setting<u64>,
    pub absolute_lifetime_seconds: Setting<u64>,
    pub cookie: Setting<String>,
    pub secure: Setting<bool>,
    pub same_site: Setting<SameSite>,
    pub path: Setting<String>,
    pub domain: Setting<String>,
}

/// One entry of `SessionConfig::drivers`: which kind of driver and its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionDriverConfig {
    /// A table in the application's database (`DatabaseSessionStore`, with
    /// the `database` feature).
    Database(DatabaseDriverConfig),
    /// A Redis connection (`RedisSessionStore`, with the `redis` feature).
    Redis(RedisDriverConfig),
    /// One file per session in a directory.
    File(FileDriverConfig),
    /// The whole session encrypted into the cookie; nothing on the server.
    Cookie(CookieDriverConfig),
    /// In-process map, lost on restart and not shared between processes.
    /// For tests and local experiments.
    Memory,
    /// A kind registered with `SessionProvider::extend`, for example `dynamodb`.
    /// Its factory reads its own settings.
    Custom(String),
}

impl SessionDriverConfig {
    /// Driver kind: `database`, `file`, `cookie`, `array`, or the custom kind.
    pub fn kind(&self) -> &str {
        match self {
            Self::Database(_) => "database",
            Self::Redis(_) => "redis",
            Self::File(_) => "file",
            Self::Cookie(_) => "cookie",
            Self::Memory => "array",
            Self::Custom(kind) => kind,
        }
    }

    /// Format checks. Values a driver needs only when it is used (the cookie
    /// key) are checked by `require`.
    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Database(config) => {
                config.connection_name()?;
                config.table_name().map(|_| ())
            }
            Self::Redis(config) => {
                config.connection_name()?;
                config.key_prefix().map(|_| ())
            }
            Self::File(config) => config.directory().and(config.fsync_enabled()).map(|_| ()),
            Self::Cookie(config) => config.check(),
            Self::Memory => Ok(()),
            Self::Custom(kind) => {
                if !is_name(kind) || BUILT_IN.contains(&kind.as_str()) {
                    return Err(format!(
                        "custom kind `{kind}` must be a valid name other than database, redis, file, cookie, or array"
                    ));
                }
                Ok(())
            }
        }
    }

    /// Checks done only for the driver in use.
    fn require(&self) -> Result<(), String> {
        match self {
            // `ApplicationKey` is provided at module build time. A configured legacy
            // key is still validated here so bad values fail before startup.
            Self::Cookie(config) if config.key.get().map_err(env)?.is_some() => config.check(),
            _ => Ok(()),
        }
    }
}

impl From<DatabaseDriverConfig> for SessionDriverConfig {
    fn from(config: DatabaseDriverConfig) -> Self {
        Self::Database(config)
    }
}

impl From<RedisDriverConfig> for SessionDriverConfig {
    fn from(config: RedisDriverConfig) -> Self {
        Self::Redis(config)
    }
}

impl From<FileDriverConfig> for SessionDriverConfig {
    fn from(config: FileDriverConfig) -> Self {
        Self::File(config)
    }
}

impl From<CookieDriverConfig> for SessionDriverConfig {
    fn from(config: CookieDriverConfig) -> Self {
        Self::Cookie(config)
    }
}

const BUILT_IN: [&str; 5] = ["database", "redis", "file", "cookie", "array"];

fn env(error: nakara_core::env::EnvError) -> String {
    error.to_string()
}

/// Settings of a `database` driver. Expected columns: `id` (`CHAR(64)`
/// primary key, the SHA-256 hex of the session id), `payload` (`TEXT`),
/// and `expires_at` (`BIGINT`, Unix seconds).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DatabaseDriverConfig {
    pub connection: Setting<String>,
    pub table: Setting<String>,
}

impl DatabaseDriverConfig {
    pub const DEFAULT_TABLE: &'static str = "sessions";

    pub fn new() -> Self {
        Self::default()
    }

    /// Name of the database connection, a key of the application's
    /// database connections (for example `"main"`). Unset means the
    /// default connection. Looked up in the container as a named
    /// `Database`, so this crate needs the database module.
    pub fn connection(mut self, connection: impl Into<Setting<String>>) -> Self {
        self.connection = connection.into();
        self
    }

    /// The connection name, or `None` for the default connection.
    pub fn connection_name(&self) -> Result<Option<&str>, String> {
        let name = self.connection.get().map_err(env)?.map(String::as_str);
        if let Some(name) = name
            && !is_identifier(name)
        {
            return Err("connection must be 1-64 characters of a-z, 0-9, or _".into());
        }
        Ok(name)
    }

    /// A plain identifier (a-z, 0-9, `_`). Defaults to `sessions`.
    pub fn table(mut self, table: impl Into<Setting<String>>) -> Self {
        self.table = table.into();
        self
    }

    /// The table, or `DEFAULT_TABLE` when unset; checked to be a plain
    /// identifier, so store implementations can put it into SQL.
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

/// Settings of a `redis` driver: one key per session, `<prefix><hash>`,
/// expiring with the session (Redis `EX`), so Redis removes old sessions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedisDriverConfig {
    pub connection: Setting<String>,
    pub prefix: Setting<String>,
}

impl RedisDriverConfig {
    pub const DEFAULT_PREFIX: &'static str = "nakara_session:";

    pub fn new() -> Self {
        Self::default()
    }

    /// Name of the Redis connection, a key of the application's Redis
    /// connections. Unset means the default connection. Looked up in the
    /// container as a named `redis::Client`, so this crate needs no Redis
    /// module.
    pub fn connection(mut self, connection: impl Into<Setting<String>>) -> Self {
        self.connection = connection.into();
        self
    }

    /// Key prefix, so sessions can share a Redis database with other data.
    /// Defaults to `nakara_session:`.
    pub fn prefix(mut self, prefix: impl Into<Setting<String>>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// The connection name, or `None` for the default connection.
    pub fn connection_name(&self) -> Result<Option<&str>, String> {
        let name = self.connection.get().map_err(env)?.map(String::as_str);
        if let Some(name) = name
            && !is_identifier(name)
        {
            return Err("connection must be 1-64 characters of a-z, 0-9, or _".into());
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

/// Settings of a `file` driver: one file per session in `path`, named by
/// the SHA-256 hash of the session id. Only for a single server, or servers
/// sharing the directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDriverConfig {
    pub path: Setting<String>,
    pub fsync: Setting<bool>,
}

impl FileDriverConfig {
    pub const DEFAULT_PATH: &'static str = "storage/sessions";
    pub const DEFAULT_FSYNC: bool = true;

    pub fn new() -> Self {
        Self::default()
    }

    /// Directory of the session files; relative paths start at the working
    /// directory. Defaults to `storage/sessions`.
    pub fn path(mut self, path: impl Into<Setting<String>>) -> Self {
        self.path = path.into();
        self
    }

    /// Whether every session write is flushed to disk before it returns.
    /// Defaults to `true`: a session survives a crash or power loss. `false`
    /// skips the flush, which costs milliseconds per write on some systems
    /// (macOS `F_FULLFSYNC`, network and cloud disks). After a crash, the
    /// newest sessions can then be missing or unreadable; `session:prune`
    /// removes unreadable files.
    pub fn fsync(mut self, fsync: impl Into<Setting<bool>>) -> Self {
        self.fsync = fsync.into();
        self
    }

    pub fn fsync_enabled(&self) -> Result<bool, String> {
        self.fsync.resolve(Self::DEFAULT_FSYNC).map_err(env)
    }

    pub fn directory(&self) -> Result<PathBuf, String> {
        let path = self.path.resolve(Self::DEFAULT_PATH.into()).map_err(env)?;
        if path.trim().is_empty() {
            return Err("path must not be empty".into());
        }
        Ok(path.into())
    }
}

/// Settings of a `cookie` driver: the session is encrypted into the cookie
/// with XChaCha20-Poly1305, using a key derived from the application-wide
/// `APP_KEY` (or a legacy per-driver override). Browsers limit
/// a cookie to about 4 KB. Regenerating or invalidating cannot revoke a
/// copied cookie; it stays valid until it expires. Changing the key ends
/// every session.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CookieDriverConfig {
    pub key: Setting<String>,
}

impl CookieDriverConfig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Legacy per-driver key. Prefer the application-wide `APP_KEY`; this
    /// override is only for migrating existing cookie ciphertext.
    pub fn key(mut self, key: impl Into<Setting<String>>) -> Self {
        self.key = key.into();
        self
    }

    fn check(&self) -> Result<(), String> {
        match self.key.get().map_err(env)? {
            Some(key) if key.len() < 32 => Err("key must be at least 32 bytes".into()),
            _ => Ok(()),
        }
    }

    pub(crate) fn secret<'a>(
        &'a self,
        app_key: Option<&'a nakara_core::ApplicationKey>,
    ) -> Result<&'a str, String> {
        self.check()?;
        match self.key.get().map_err(env)? {
            Some(key) => Ok(key),
            None => app_key
                .ok_or_else(|| "APP_KEY is required for the cookie driver".to_owned())?
                .secret(),
        }
    }
}

impl fmt::Debug for CookieDriverConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = match &self.key {
            Setting::Unset => "Unset",
            Setting::Value(_) => "[REDACTED]",
            Setting::Invalid(_) => "Invalid",
        };
        f.debug_struct("CookieDriverConfig")
            .field("key", &key)
            .finish()
    }
}

/// `SameSite` attribute of the session cookie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SameSite {
    #[default]
    Lax,
    Strict,
    /// Sent on cross-site requests too; requires `secure`.
    None,
}

impl SameSite {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lax => "Lax",
            Self::Strict => "Strict",
            Self::None => "None",
        }
    }
}

/// Parses `lax`, `strict`, or `none`, ignoring case, so it can be read with
/// `env::parse("SESSION_SAME_SITE")`.
impl FromStr for SameSite {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "lax" => Ok(Self::Lax),
            "strict" => Ok(Self::Strict),
            "none" => Ok(Self::None),
            _ => Err("must be lax, strict, or none"),
        }
    }
}

/// Lifetime and cookie settings with defaults filled in and checked.
#[derive(Clone, Debug)]
pub(crate) struct Resolved {
    pub lifetime_seconds: u64,
    pub absolute_lifetime_seconds: u64,
    pub cookie: String,
    pub secure: bool,
    pub same_site: SameSite,
    pub path: String,
    pub domain: Option<String>,
}

impl SessionConfig {
    /// 2 hours by default.
    pub const DEFAULT_LIFETIME_SECONDS: u64 = 2 * 3600;
    /// 7 days by default.
    pub const DEFAULT_ABSOLUTE_LIFETIME_SECONDS: u64 = 7 * 24 * 3600;
    /// Used when `secure` is on, `path` is `/`, and no `domain` is set, the
    /// conditions of the `__Host-` prefix (RFC 6265bis §4.1.3): the browser
    /// then refuses to let another host or path overwrite the cookie.
    pub const DEFAULT_HOST_COOKIE: &'static str = "__Host-nakara_session";
    /// Used when the cookie cannot carry the `__Host-` prefix.
    pub const DEFAULT_COOKIE: &'static str = "nakara_session";
    pub const DEFAULT_SECURE: bool = true;
    pub const DEFAULT_PATH: &'static str = "/";

    /// Driver in use `driver`, with no drivers yet.
    pub fn new(driver: impl Into<Setting<String>>) -> Self {
        Self {
            driver: driver.into(),
            drivers: BTreeMap::new(),
            lifetime_seconds: Setting::Unset,
            absolute_lifetime_seconds: Setting::Unset,
            cookie: Setting::Unset,
            secure: Setting::Unset,
            same_site: Setting::Unset,
            path: Setting::Unset,
            domain: Setting::Unset,
        }
    }

    /// Adds driver `name` with its settings. A later driver with the same
    /// name replaces the earlier one.
    pub fn driver(
        mut self,
        name: impl Into<String>,
        config: impl Into<SessionDriverConfig>,
    ) -> Self {
        self.drivers.insert(name.into(), config.into());
        self
    }

    /// Idle lifetime: a session expires this long after its last write.
    /// Greater than zero, at most 400 days.
    pub fn lifetime_seconds(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.lifetime_seconds = seconds.into();
        self
    }

    /// Absolute lifetime: a session ends this long after login (or after its
    /// first write, for a guest) however active it is. Greater than
    /// `lifetime_seconds`, at most 400 days. Defaults to 7 days.
    pub fn absolute_lifetime_seconds(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.absolute_lifetime_seconds = seconds.into();
        self
    }

    /// Cookie name: letters, digits, `_`, `-`, or `.`. Unset gives
    /// `__Host-nakara_session` when `secure` is on, `path` is `/`, and no
    /// `domain` is set, otherwise `nakara_session`. A name that starts with
    /// `__Host-` needs those same three conditions.
    pub fn cookie(mut self, cookie: impl Into<Setting<String>>) -> Self {
        self.cookie = cookie.into();
        self
    }

    /// Set `false` only for local development over plain HTTP.
    pub fn secure(mut self, secure: impl Into<Setting<bool>>) -> Self {
        self.secure = secure.into();
        self
    }

    /// Defaults to `SameSite::Lax`.
    pub fn same_site(mut self, same_site: impl Into<Setting<SameSite>>) -> Self {
        self.same_site = same_site.into();
        self
    }

    /// Cookie path; starts with `/`. Defaults to `/`.
    pub fn path(mut self, path: impl Into<Setting<String>>) -> Self {
        self.path = path.into();
        self
    }

    /// Cookie domain. Unset means the cookie goes only to the host that set it.
    pub fn domain(mut self, domain: impl Into<Setting<String>>) -> Self {
        self.domain = domain.into();
        self
    }

    /// Name and settings of the driver in use.
    pub fn current_driver(&self) -> Result<(&str, &SessionDriverConfig), String> {
        let name = self.driver.required("driver")?;
        let config = self
            .drivers
            .get(name)
            .ok_or_else(|| format!("driver `{name}` is not defined in drivers"))?;
        Ok((name, config))
    }

    pub(crate) fn resolve(&self) -> Result<Resolved, String> {
        let secure = self.secure.resolve(Self::DEFAULT_SECURE).map_err(env)?;
        let path = self.path.resolve(Self::DEFAULT_PATH.into()).map_err(env)?;
        let domain = self.domain.get().map_err(env)?.cloned();
        let cookie = match self.cookie.get().map_err(env)? {
            Some(name) => name.clone(),
            None if secure && path == "/" && domain.is_none() => Self::DEFAULT_HOST_COOKIE.into(),
            None => Self::DEFAULT_COOKIE.into(),
        };
        let config = Resolved {
            lifetime_seconds: self
                .lifetime_seconds
                .resolve(Self::DEFAULT_LIFETIME_SECONDS)
                .map_err(env)?,
            absolute_lifetime_seconds: self
                .absolute_lifetime_seconds
                .resolve(Self::DEFAULT_ABSOLUTE_LIFETIME_SECONDS)
                .map_err(env)?,
            cookie,
            secure,
            same_site: self.same_site.resolve(SameSite::Lax).map_err(env)?,
            path,
            domain,
        };
        if config.lifetime_seconds == 0 {
            return Err("lifetime_seconds must be greater than zero".into());
        }
        // Max-Age is sent as seconds; keep expiry arithmetic far from overflow.
        if config.lifetime_seconds > 400 * 24 * 3600 {
            return Err("lifetime_seconds must be at most 400 days".into());
        }
        if config.absolute_lifetime_seconds > 400 * 24 * 3600 {
            return Err("absolute_lifetime_seconds must be at most 400 days".into());
        }
        if config.absolute_lifetime_seconds <= config.lifetime_seconds {
            return Err(
                "absolute_lifetime_seconds must be greater than lifetime_seconds; raise it or lower lifetime_seconds"
                    .into(),
            );
        }
        if !is_token(&config.cookie, |b| matches!(b, b'_' | b'-' | b'.')) {
            return Err("cookie must contain only letters, digits, _, -, or .".into());
        }
        if config.same_site == SameSite::None && !config.secure {
            return Err("same_site none requires secure".into());
        }
        if !config.path.starts_with('/')
            || !config
                .path
                .bytes()
                .all(|b| b.is_ascii_graphic() && b != b';')
        {
            return Err("path must start with / and contain no spaces or ;".into());
        }
        if let Some(domain) = &config.domain
            && !is_token(domain, |b| matches!(b, b'.' | b'-'))
        {
            return Err("domain must contain only letters, digits, ., or -".into());
        }
        if config.cookie.starts_with("__Host-")
            && !(config.secure && config.path == "/" && config.domain.is_none())
        {
            return Err(
                "a cookie named __Host-* needs secure on, path / and no domain; browsers reject it otherwise"
                    .into(),
            );
        }
        Ok(config)
    }
}

impl nakara_core::Configuration for SessionConfig {
    /// Checks the lifetime and cookie settings, every driver's name and
    /// settings, that `driver` is a key of `drivers`, and what the driver in
    /// use requires (the cookie key).
    fn validate(&self) -> Result<(), String> {
        self.resolve()?;
        for (name, driver) in &self.drivers {
            if !is_name(name) {
                return Err(format!(
                    "driver name `{name}` must be 1-16 characters of a-z, 0-9, or _"
                ));
            }
            driver
                .validate()
                .map_err(|error| format!("driver `{name}`: {error}"))?;
        }
        let (name, driver) = self.current_driver()?;
        driver
            .require()
            .map_err(|error| format!("driver `{name}`: {error}"))
    }
}

fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 16
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_token(value: &str, extra: impl Fn(u8) -> bool) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || extra(b))
}

fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.as_bytes()[0].is_ascii_digit()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
