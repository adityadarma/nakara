use std::collections::BTreeMap;

use nakara_core::Setting;

#[cfg(feature = "argon2id")]
use crate::Argon2idConfig;
#[cfg(feature = "bcrypt")]
use crate::BcryptConfig;
#[cfg(feature = "scrypt")]
use crate::ScryptConfig;

/// Password hashing settings supplied by the application (for example
/// `app/src/config/hash.rs`). Data only:
///
/// - `default`: the driver for new hashes, a key of `drivers`. Unset means
///   `HashConfig::DEFAULT_DRIVER` (`argon2id`);
/// - `drivers`: driver name to its settings.
///
/// ```ignore
/// HashConfig::new()
///     .default(env::string("HASH_DRIVER"))
///     .driver("bcrypt", BcryptConfig::new().cost(env::parse("HASH_BCRYPT_COST")))
/// ```
///
/// `HashConfig::new` starts with the built-in drivers `argon2id`, `bcrypt`,
/// and `scrypt`, every value unset. A value the application leaves unset,
/// or reads from an env variable that is not set, uses the framework
/// default. Without a loader the framework uses `HashConfig::new()`. Turned
/// into a hasher with `Hash::from_config`. Existing hashes from other
/// algorithms still verify and are flagged by `needs_rehash`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashConfig {
    pub default: Setting<String>,
    pub drivers: BTreeMap<String, HashDriverConfig>,
}

impl HashConfig {
    pub const DEFAULT_DRIVER: &'static str = "argon2id";

    /// Built-in drivers at their framework defaults; `default` unset.
    // No `Default` impl: `HashConfig::default()` would resolve to the
    // `default` setter below and fail to compile.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let config = Self {
            default: Setting::Unset,
            drivers: BTreeMap::new(),
        };
        #[cfg(feature = "argon2id")]
        let config = config.driver("argon2id", Argon2idConfig::new());
        #[cfg(feature = "bcrypt")]
        let config = config.driver("bcrypt", BcryptConfig::new());
        #[cfg(feature = "scrypt")]
        let config = config.driver("scrypt", ScryptConfig::new());
        config
    }

    /// Driver for new hashes, a key of `drivers`.
    pub fn default(mut self, driver: impl Into<Setting<String>>) -> Self {
        self.default = driver.into();
        self
    }

    /// Adds driver `name`, or replaces its settings.
    pub fn driver(mut self, name: impl Into<String>, config: impl Into<HashDriverConfig>) -> Self {
        self.drivers.insert(name.into(), config.into());
        self
    }

    /// Name of the default driver: `default`, or `DEFAULT_DRIVER` when unset.
    pub fn default_name(&self) -> Result<&str, String> {
        Ok(self
            .default
            .get()
            .map_err(|error| error.to_string())?
            .map_or(Self::DEFAULT_DRIVER, String::as_str))
    }

    /// Settings of the default driver.
    pub fn default_driver(&self) -> Result<&HashDriverConfig, String> {
        let name = self.default_name()?;
        self.drivers
            .get(name)
            .ok_or_else(|| format!("default hash driver `{name}` is not defined in drivers"))
    }
}

/// One entry of `HashConfig::drivers`: which algorithm and its costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashDriverConfig {
    #[cfg(feature = "argon2id")]
    Argon2id(Argon2idConfig),
    #[cfg(feature = "bcrypt")]
    Bcrypt(BcryptConfig),
    #[cfg(feature = "scrypt")]
    Scrypt(ScryptConfig),
}

impl HashDriverConfig {
    /// Algorithm: `argon2id`, `bcrypt`, or `scrypt`.
    pub fn kind(&self) -> &'static str {
        match *self {
            #[cfg(feature = "argon2id")]
            Self::Argon2id(_) => "argon2id",
            #[cfg(feature = "bcrypt")]
            Self::Bcrypt(_) => "bcrypt",
            #[cfg(feature = "scrypt")]
            Self::Scrypt(_) => "scrypt",
        }
    }

    fn validate(&self) -> Result<(), crate::HashError> {
        match self {
            #[cfg(feature = "argon2id")]
            Self::Argon2id(config) => config.validate(),
            #[cfg(feature = "bcrypt")]
            Self::Bcrypt(config) => config.validate(),
            #[cfg(feature = "scrypt")]
            Self::Scrypt(config) => config.validate(),
            #[cfg(not(any(feature = "argon2id", feature = "bcrypt", feature = "scrypt")))]
            _ => unreachable!("no hash driver is compiled in"),
        }
    }
}

#[cfg(feature = "argon2id")]
impl From<Argon2idConfig> for HashDriverConfig {
    fn from(config: Argon2idConfig) -> Self {
        Self::Argon2id(config)
    }
}

#[cfg(feature = "bcrypt")]
impl From<BcryptConfig> for HashDriverConfig {
    fn from(config: BcryptConfig) -> Self {
        Self::Bcrypt(config)
    }
}

#[cfg(feature = "scrypt")]
impl From<ScryptConfig> for HashDriverConfig {
    fn from(config: ScryptConfig) -> Self {
        Self::Scrypt(config)
    }
}

fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 16
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl nakara_core::Configuration for HashConfig {
    /// Checks that `default` is a key of `drivers`, driver names, and the
    /// cost limits of every driver.
    fn validate(&self) -> Result<(), String> {
        for (name, driver) in &self.drivers {
            if !is_name(name) {
                return Err(format!(
                    "hash driver name `{name}` must be 1-16 characters of a-z, 0-9, or _"
                ));
            }
            driver.validate().map_err(|error| match error {
                crate::HashError::Configuration(message) => {
                    format!("hash driver `{name}`: {message}")
                }
                other => format!("hash driver `{name}`: {other}"),
            })?;
        }
        self.default_driver().map(|_| ())
    }

    /// Built-in drivers at their defaults; Argon2id for new hashes.
    fn fallback() -> Option<Self> {
        Some(Self::new())
    }
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
