use std::{collections::BTreeMap, str::FromStr};

use nakara_core::Setting;

/// Authentication settings supplied by the application (`src/config/auth.rs`).
/// Data only:
///
/// - `guard`: the default guard, a key of `guards`. Required;
/// - `guards`: guard name to the driver it uses, a key of `drivers`;
/// - `drivers`: driver name to its settings.
///
/// ```ignore
/// AuthConfig::new(env::string("AUTH_GUARD").default("web"))
///     .driver("session", SessionDriverConfig::new())
///     .driver("token", TokenDriverConfig::new()
///         .prefix(env::string("AUTH_TOKEN_PREFIX"))
///         .expiry(env::parse("AUTH_TOKEN_EXPIRY")))
///     .guard("web", "session", "users")
///     .guard("api", "token", "users")
/// ```
///
/// Driver settings left unset, or read from env variables that are not set,
/// use the `DEFAULT_*` constants of their config type. The framework
/// registers the built-in `token`, `session`, and `basic` drivers and builds
/// every guard from this config (see `AuthManager::builder`). Session
/// storage, lifetime, and cookie settings belong to `nakara_session::SessionDriverConfig`
/// (`src/config/session.rs`), shared by every session guard. Validated when
/// loaded. There is no fallback, because the guards belong to the application.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthConfig {
    /// Guard used by `CurrentUser` and `AuthManager::default_guard`.
    pub guard: Setting<String>,
    pub guards: BTreeMap<String, GuardConfig>,
    pub drivers: BTreeMap<String, DriverConfig>,
    /// Named providers declared by the application. Implementations are bound
    /// at runtime through `AuthManagerBuilder::provider`.
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Limits on failed `Auth::attempt` and basic credential checks.
    pub throttle: ThrottleConfig,
    /// Calls the listeners registered with `AuthManagerBuilder::on` for every
    /// `AuthEvent`. Off unless set to `true` (`AUTH_EVENTS`).
    pub events: Setting<bool>,
}

impl AuthConfig {
    /// Default guard `guard`, with no guards or drivers yet.
    pub fn new(guard: impl Into<Setting<String>>) -> Self {
        Self {
            guard: guard.into(),
            guards: BTreeMap::new(),
            drivers: BTreeMap::new(),
            providers: BTreeMap::new(),
            throttle: ThrottleConfig::new(),
            events: Setting::Unset,
        }
    }

    /// Turns `AuthEvent` delivery on or off. Defaults to off.
    pub fn events(mut self, enabled: impl Into<Setting<bool>>) -> Self {
        self.events = enabled.into();
        self
    }

    /// Whether `AuthEvent`s reach listeners.
    pub fn events_enabled(&self) -> Result<bool, String> {
        self.events
            .resolve(false)
            .map_err(|error| format!("events: {error}"))
    }

    /// Replaces the login throttling settings (enabled by default).
    pub fn throttle(mut self, throttle: ThrottleConfig) -> Self {
        self.throttle = throttle;
        self
    }

    /// Adds guard `name` served by `driver` and backed by named `provider`.
    /// A later guard with the same name replaces the earlier one.
    pub fn guard(
        mut self,
        name: impl Into<String>,
        driver: impl Into<String>,
        provider: impl Into<String>,
    ) -> Self {
        self.guards.insert(
            name.into(),
            GuardConfig {
                driver: driver.into(),
                provider: provider.into(),
            },
        );
        self
    }

    /// Declares a named user provider. The runtime implementation is registered
    /// through `AuthManagerBuilder::provider`.
    pub fn provider(mut self, name: impl Into<String>, config: impl Into<ProviderConfig>) -> Self {
        self.providers.insert(name.into(), config.into());
        self
    }

    /// Adds driver `name` with its settings. A later driver with the same
    /// name replaces the earlier one.
    pub fn driver(mut self, name: impl Into<String>, config: impl Into<DriverConfig>) -> Self {
        self.drivers.insert(name.into(), config.into());
        self
    }

    /// Name of the default guard.
    pub fn default_guard(&self) -> Result<&str, String> {
        self.guard.required("guard").map(String::as_str)
    }
}

/// One entry of `AuthConfig::guards`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardConfig {
    /// A key of `AuthConfig::drivers`.
    pub driver: String,
    pub provider: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderConfig {
    Database(DatabaseProviderConfig),
    Custom,
}

impl ProviderConfig {
    pub fn custom() -> Self {
        Self::Custom
    }
}

impl From<DatabaseProviderConfig> for ProviderConfig {
    fn from(config: DatabaseProviderConfig) -> Self {
        Self::Database(config)
    }
}

/// Database mapping for a user provider. Defaults follow the conventional
/// `users(id, email, password)` schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseProviderConfig {
    pub table: String,
    pub id_column: String,
    pub uid_column: String,
    pub password_column: String,
    /// Text column (`VARCHAR(64)` or longer, nullable) that keeps the hash of
    /// the user's remember-me token. `None` turns remember-me off.
    pub remember_column: Option<String>,
}

impl Default for DatabaseProviderConfig {
    fn default() -> Self {
        Self {
            table: "users".into(),
            id_column: "id".into(),
            uid_column: "email".into(),
            password_column: "password".into(),
            remember_column: None,
        }
    }
}

impl DatabaseProviderConfig {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn table(mut self, value: impl Into<String>) -> Self {
        self.table = value.into();
        self
    }
    pub fn id_column(mut self, value: impl Into<String>) -> Self {
        self.id_column = value.into();
        self
    }
    pub fn uid_column(mut self, value: impl Into<String>) -> Self {
        self.uid_column = value.into();
        self
    }
    pub fn password_column(mut self, value: impl Into<String>) -> Self {
        self.password_column = value.into();
        self
    }
    /// Enables remember-me, stored in this column of the users table, for
    /// example `remember_token`.
    pub fn remember_column(mut self, value: impl Into<String>) -> Self {
        self.remember_column = Some(value.into());
        self
    }
}

/// One entry of `AuthConfig::drivers`: which kind of driver and its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverConfig {
    /// Opaque `Authorization: Bearer <token>` stored as a hash; revocable.
    Token(TokenDriverConfig),
    /// The user id in the request's `nakara_session::Session`, plus a CSRF
    /// check for unsafe methods; for browsers.
    Session(SessionDriverConfig),
    /// `Authorization: Basic` on every request; nothing is issued or stored.
    Basic(BasicDriverConfig),
    /// A driver kind registered with `AuthManagerBuilder::extend`. Its
    /// factory reads its own settings, for example from another config type.
    Custom(String),
}

impl DriverConfig {
    /// Driver kind: `token`, `session`, `basic`, or the custom kind.
    pub fn kind(&self) -> &str {
        match self {
            Self::Token(_) => "token",
            Self::Session(_) => "session",
            Self::Basic(_) => "basic",
            Self::Custom(kind) => kind,
        }
    }
}

impl From<TokenDriverConfig> for DriverConfig {
    fn from(config: TokenDriverConfig) -> Self {
        Self::Token(config)
    }
}

impl From<SessionDriverConfig> for DriverConfig {
    fn from(config: SessionDriverConfig) -> Self {
        Self::Session(config)
    }
}

impl From<BasicDriverConfig> for DriverConfig {
    fn from(config: BasicDriverConfig) -> Self {
        Self::Basic(config)
    }
}

fn env(error: nakara_core::env::EnvError) -> String {
    error.to_string()
}

/// Settings of a `basic` driver. Unset values use the `DEFAULT_*` constants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BasicDriverConfig {
    pub realm: Setting<String>,
    pub token_guard: Setting<String>,
}

/// `BasicDriverConfig` with defaults filled in and checked.
pub(crate) struct Basic {
    pub realm: String,
    pub token_guard: Option<String>,
}

impl BasicDriverConfig {
    pub const DEFAULT_REALM: &'static str = "app";

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// Shown by browsers in the login prompt (`WWW-Authenticate` realm).
    /// Printable ASCII without quotes or backslashes.
    pub fn realm(mut self, realm: impl Into<Setting<String>>) -> Self {
        self.realm = realm.into();
        self
    }

    /// Name of a `token` guard. When the password part of the credentials
    /// has the token format of that guard, the guard authenticates the token
    /// (the user name is ignored) instead of checking a password, so scripts
    /// can use `curl -u x:<token>`. Such a request counts as a token request:
    /// its abilities apply. Unset means passwords only.
    pub fn token_guard(mut self, guard: impl Into<Setting<String>>) -> Self {
        self.token_guard = guard.into();
        self
    }

    pub(crate) fn resolve(&self) -> Result<Basic, String> {
        let realm = self
            .realm
            .resolve(Self::DEFAULT_REALM.into())
            .map_err(env)?;
        check_realm(&realm)?;
        Ok(Basic {
            realm,
            token_guard: self.token_guard.get().map_err(env)?.cloned(),
        })
    }
}

fn check_realm(realm: &str) -> Result<(), String> {
    if realm.is_empty()
        || !realm
            .chars()
            .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ')
    {
        return Err("realm must be printable ASCII without quotes or backslashes".into());
    }
    Ok(())
}

/// How long a token lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenExpiry {
    /// This many seconds after it is issued. Greater than zero.
    After(u64),
    /// Until it is revoked. Such tokens are never pruned.
    Never,
}

/// Parses `never` (any case) or a number of seconds, so it can be read with
/// `env::parse("AUTH_TOKEN_EXPIRY")`.
impl FromStr for TokenExpiry {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("never") {
            return Ok(Self::Never);
        }
        value
            .parse()
            .map(Self::After)
            .map_err(|_| "must be `never` or a number of seconds")
    }
}

/// Settings of a `token` driver. Unset values use the `DEFAULT_*` constants.
///
/// A token is `<prefix><64 hex characters><8 hex checksum>`. Changing the
/// prefix makes every token issued before it invalid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenDriverConfig {
    pub prefix: Setting<String>,
    pub expiry: Setting<TokenExpiry>,
    pub realm: Setting<String>,
}

/// `TokenDriverConfig` with defaults filled in and checked.
pub(crate) struct Token {
    pub prefix: String,
    pub expiry: TokenExpiry,
    pub realm: String,
}

impl TokenDriverConfig {
    /// 30 days.
    pub const DEFAULT_TTL_SECONDS: u64 = 30 * 24 * 3600;
    /// Lets secret scanners recognise a leaked token.
    pub const DEFAULT_PREFIX: &'static str = "nkt_";
    pub const DEFAULT_REALM: &'static str = "app";

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// Text in front of every token: at most 16 characters of a-z, 0-9, or
    /// `_`. An empty prefix turns the prefix off. Defaults to `nkt_`.
    pub fn prefix(mut self, prefix: impl Into<Setting<String>>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// How long tokens issued without an explicit expiry live. Defaults to
    /// 30 days.
    pub fn expiry(mut self, expiry: impl Into<Setting<TokenExpiry>>) -> Self {
        self.expiry = expiry.into();
        self
    }

    /// Shorthand for `expiry(TokenExpiry::After(ttl))`. Greater than zero.
    pub fn ttl_seconds(mut self, ttl: impl Into<Setting<u64>>) -> Self {
        self.expiry = ttl.into().map(TokenExpiry::After);
        self
    }

    /// Shorthand for `expiry(TokenExpiry::Never)`.
    pub fn never_expires(mut self) -> Self {
        self.expiry = Setting::Value(TokenExpiry::Never);
        self
    }

    /// Realm of the `WWW-Authenticate: Bearer` challenge. Printable ASCII
    /// without quotes or backslashes. Defaults to `app`.
    pub fn realm(mut self, realm: impl Into<Setting<String>>) -> Self {
        self.realm = realm.into();
        self
    }

    pub(crate) fn resolve(&self) -> Result<Token, String> {
        let prefix = self
            .prefix
            .resolve(Self::DEFAULT_PREFIX.into())
            .map_err(env)?;
        if prefix.len() > 16
            || !prefix
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err("prefix must be at most 16 characters of a-z, 0-9, or _".into());
        }
        let expiry = self
            .expiry
            .resolve(TokenExpiry::After(Self::DEFAULT_TTL_SECONDS))
            .map_err(env)?;
        if expiry == TokenExpiry::After(0) {
            return Err("ttl_seconds must be greater than zero".into());
        }
        let realm = self
            .realm
            .resolve(Self::DEFAULT_REALM.into())
            .map_err(env)?;
        check_realm(&realm)?;
        Ok(Token {
            prefix,
            expiry,
            realm,
        })
    }
}

/// Limits on failed logins (`Auth::attempt`, `Auth::validate`, and basic
/// credential checks). Two counters apply, both reset by their decay time:
///
/// - per guard, user and client address: `max_attempts` in `decay_seconds`;
///   a successful login clears it. It applies when the request carries a
///   `ClientAddress`, which the server adapters set from the socket (behind
///   a proxy, a middleware that trusts its own proxy replaces it);
/// - per guard and user: `account_max_attempts` in `account_decay_seconds`
///   (NIST SP 800-63B-3 §5.2.2 allows at most 100 consecutive failures).
///
/// A user over a limit gets `AuthError::TooManyAttempts` (429 with
/// `Retry-After`) even with the right password. Enabled by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThrottleConfig {
    pub disabled: bool,
    pub max_attempts: Setting<u32>,
    pub decay_seconds: Setting<u64>,
    pub account_max_attempts: Setting<u32>,
    pub account_decay_seconds: Setting<u64>,
}

/// `ThrottleConfig` with defaults filled in and checked; `None` when off.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Throttling {
    pub max_attempts: u32,
    pub decay_seconds: u64,
    pub account_max_attempts: u32,
    pub account_decay_seconds: u64,
}

impl ThrottleConfig {
    pub const DEFAULT_MAX_ATTEMPTS: u32 = 5;
    pub const DEFAULT_DECAY_SECONDS: u64 = 60;
    pub const DEFAULT_ACCOUNT_MAX_ATTEMPTS: u32 = 100;
    pub const DEFAULT_ACCOUNT_DECAY_SECONDS: u64 = 3600;

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// No throttling at all.
    pub fn disabled() -> Self {
        Self {
            disabled: true,
            ..Self::default()
        }
    }

    /// Greater than zero. Defaults to 5.
    pub fn max_attempts(mut self, value: impl Into<Setting<u32>>) -> Self {
        self.max_attempts = value.into();
        self
    }

    /// Greater than zero. Defaults to 60.
    pub fn decay_seconds(mut self, value: impl Into<Setting<u64>>) -> Self {
        self.decay_seconds = value.into();
        self
    }

    /// Greater than zero. Defaults to 100.
    pub fn account_max_attempts(mut self, value: impl Into<Setting<u32>>) -> Self {
        self.account_max_attempts = value.into();
        self
    }

    /// Greater than zero. Defaults to 3600.
    pub fn account_decay_seconds(mut self, value: impl Into<Setting<u64>>) -> Self {
        self.account_decay_seconds = value.into();
        self
    }

    pub(crate) fn resolve(&self) -> Result<Option<Throttling>, String> {
        let throttling = Throttling {
            max_attempts: self
                .max_attempts
                .resolve(Self::DEFAULT_MAX_ATTEMPTS)
                .map_err(env)?,
            decay_seconds: self
                .decay_seconds
                .resolve(Self::DEFAULT_DECAY_SECONDS)
                .map_err(env)?,
            account_max_attempts: self
                .account_max_attempts
                .resolve(Self::DEFAULT_ACCOUNT_MAX_ATTEMPTS)
                .map_err(env)?,
            account_decay_seconds: self
                .account_decay_seconds
                .resolve(Self::DEFAULT_ACCOUNT_DECAY_SECONDS)
                .map_err(env)?,
        };
        if self.disabled {
            return Ok(None);
        }
        if throttling.max_attempts == 0
            || throttling.decay_seconds == 0
            || throttling.account_max_attempts == 0
            || throttling.account_decay_seconds == 0
        {
            return Err("throttle limits and decay times must be greater than zero".into());
        }
        Ok(Some(throttling))
    }
}

/// Settings of a `session` driver. Where and how long sessions live is set
/// once for the application in `nakara_session::SessionDriverConfig`; a session
/// guard only keeps its user id in the session, under `login_<guard>`.
///
/// Remember-me needs a `UserProvider` that stores tokens
/// (`supports_remember`); the cookie is `remember_<guard>`, with the
/// attributes of the session cookie.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionDriverConfig {
    pub remember_seconds: Setting<u64>,
}

impl SessionDriverConfig {
    /// 30 days.
    pub const DEFAULT_REMEMBER_SECONDS: u64 = 30 * 24 * 3600;

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// How long the remember-me cookie lives. Greater than zero. Defaults to
    /// 30 days.
    pub fn remember_seconds(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.remember_seconds = seconds.into();
        self
    }

    pub(crate) fn resolve(&self) -> Result<u64, String> {
        let seconds = self
            .remember_seconds
            .resolve(Self::DEFAULT_REMEMBER_SECONDS)
            .map_err(env)?;
        if seconds == 0 {
            return Err("remember_seconds must be greater than zero".into());
        }
        Ok(seconds)
    }
}

const BUILT_IN: [&str; 3] = ["token", "session", "basic"];

/// Guard names are stored with each token/session credential, so guard and
/// driver names are kept short and simple. 16 is the width of the `guard`
/// column of the access token table.
pub(crate) fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 16
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Checks one driver's settings.
fn validate_driver(driver: &DriverConfig) -> Result<(), String> {
    match driver {
        DriverConfig::Token(token) => token.resolve().map(|_| ()),
        DriverConfig::Session(session) => session.resolve().map(|_| ()),
        DriverConfig::Basic(basic) => basic.resolve().map(|_| ()),
        DriverConfig::Custom(kind) => {
            if !is_name(kind) || BUILT_IN.contains(&kind.as_str()) {
                return Err(format!(
                    "custom kind `{kind}` must be a valid name other than token, session, or basic"
                ));
            }
            Ok(())
        }
    }
}

impl nakara_core::Configuration for AuthConfig {
    /// Besides each driver's settings, checks that `guard` is a key of
    /// `guards` and that every guard's driver is a key of `drivers`.
    fn validate(&self) -> Result<(), String> {
        for (name, driver) in &self.drivers {
            if !is_name(name) {
                return Err(format!(
                    "driver name `{name}` must be 1-16 characters of a-z, 0-9, or _"
                ));
            }
            validate_driver(driver).map_err(|error| format!("driver `{name}`: {error}"))?;
        }
        for (name, guard) in &self.guards {
            if !is_name(name) {
                return Err(format!(
                    "guard name `{name}` must be 1-16 characters of a-z, 0-9, or _"
                ));
            }
            if !self.drivers.contains_key(&guard.driver) {
                return Err(format!(
                    "guard `{name}`: driver `{}` is not defined in drivers",
                    guard.driver
                ));
            }
            if !self.providers.contains_key(&guard.provider) {
                return Err(format!(
                    "guard `{name}`: provider `{}` is not defined in providers",
                    guard.provider
                ));
            }
        }
        for (name, guard) in &self.guards {
            if let DriverConfig::Basic(basic) = &self.drivers[&guard.driver]
                && let Some(target) = basic.resolve()?.token_guard
            {
                let uses_token = self
                    .guards
                    .get(&target)
                    .is_some_and(|other| self.drivers[&other.driver].kind() == "token");
                if !uses_token {
                    return Err(format!(
                        "guard `{name}`: token_guard `{target}` must be a guard that uses a token driver"
                    ));
                }
            }
        }
        self.throttle
            .resolve()
            .map_err(|error| format!("throttle: {error}"))?;
        self.events_enabled()?;
        let guard = self.default_guard()?;
        if !self.guards.contains_key(guard) {
            return Err(format!("default guard `{guard}` is not defined in guards"));
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
