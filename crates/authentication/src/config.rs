use std::collections::BTreeMap;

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
///     .driver("token", TokenDriverConfig::new().ttl_seconds(env::parse("AUTH_TOKEN_TTL")))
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthConfig {
    /// Guard used by `CurrentUser` and `AuthManager::default_guard`.
    pub guard: Setting<String>,
    pub guards: BTreeMap<String, GuardConfig>,
    pub drivers: BTreeMap<String, DriverConfig>,
    /// Named providers declared by the application. Implementations are bound
    /// at runtime through `AuthManagerBuilder::provider`.
    pub providers: BTreeMap<String, ProviderConfig>,
}

impl AuthConfig {
    /// Default guard `guard`, with no guards or drivers yet.
    pub fn new(guard: impl Into<Setting<String>>) -> Self {
        Self {
            guard: guard.into(),
            guards: BTreeMap::new(),
            drivers: BTreeMap::new(),
            providers: BTreeMap::new(),
        }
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
}

impl Default for DatabaseProviderConfig {
    fn default() -> Self {
        Self {
            table: "users".into(),
            id_column: "id".into(),
            uid_column: "email".into(),
            password_column: "password".into(),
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
    realm: Setting<String>,
}

/// `BasicDriverConfig` with defaults filled in and checked.
pub(crate) struct Basic {
    pub realm: String,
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

    pub(crate) fn resolve(&self) -> Result<Basic, String> {
        let realm = self
            .realm
            .resolve(Self::DEFAULT_REALM.into())
            .map_err(env)?;
        if realm.is_empty()
            || !realm
                .chars()
                .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ')
        {
            return Err("realm must be printable ASCII without quotes or backslashes".into());
        }
        Ok(Basic { realm })
    }
}

/// Settings of a `token` driver. Unset values use the `DEFAULT_*` constants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenDriverConfig {
    ttl_seconds: Setting<u64>,
}

/// `TokenDriverConfig` with defaults filled in and checked.
pub(crate) struct Token {
    pub ttl_seconds: u64,
}

impl TokenDriverConfig {
    /// 30 days.
    pub const DEFAULT_TTL_SECONDS: u64 = 30 * 24 * 3600;

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// Greater than zero.
    pub fn ttl_seconds(mut self, ttl: impl Into<Setting<u64>>) -> Self {
        self.ttl_seconds = ttl.into();
        self
    }

    pub(crate) fn resolve(&self) -> Result<Token, String> {
        let ttl_seconds = self
            .ttl_seconds
            .resolve(Self::DEFAULT_TTL_SECONDS)
            .map_err(env)?;
        positive(ttl_seconds)?;
        Ok(Token { ttl_seconds })
    }
}

fn positive(ttl_seconds: u64) -> Result<(), String> {
    if ttl_seconds == 0 {
        return Err("ttl_seconds must be greater than zero".into());
    }
    Ok(())
}

/// Settings of a `session` driver. Where and how long sessions live is set
/// once for the application in `nakara_session::SessionDriverConfig`; a session
/// guard only keeps its user id in the session, under `login_<guard>`.
/// Remember-me settings are planned here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionDriverConfig {}

impl SessionDriverConfig {
    pub fn new() -> Self {
        Self::default()
    }
}

const BUILT_IN: [&str; 3] = ["token", "session", "basic"];

/// Guard names are stored with each token/session credential, so guard and
/// driver names are kept short and simple.
fn is_name(value: &str) -> bool {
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
        DriverConfig::Session(_) => Ok(()),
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
