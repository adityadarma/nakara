#[cfg(not(any(feature = "argon2id", feature = "bcrypt", feature = "scrypt")))]
compile_error!("nakara-hash needs at least one driver feature: `argon2id`, `bcrypt`, or `scrypt`");

mod config;
mod driver;
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;

use std::{fmt, sync::Arc};

pub use config::{HashConfig, HashDriverConfig};
#[cfg(feature = "argon2id")]
pub use driver::{Argon2id, Argon2idConfig};
#[cfg(feature = "bcrypt")]
pub use driver::{Bcrypt, BcryptConfig};
#[cfg(feature = "scrypt")]
pub use driver::{Scrypt, ScryptConfig};

/// Driver abstraction for password hashing algorithms. Operations run on the blocking pool.
pub trait HashDriver: Send + Sync + 'static {
    /// Identifier PHC or bcrypt; custom drivers may override to enable migration.
    fn algorithm(&self) -> &'static str {
        "custom"
    }
    fn make(&self, password: &str) -> Result<String, HashError>;
    fn check(&self, password: &str, hash: &str) -> bool;
    fn needs_rehash(&self, hash: &str) -> bool;
}

#[derive(Debug)]
pub enum HashError {
    Configuration(String),
    Hashing(String),
    Task(tokio::task::JoinError),
}

impl fmt::Display for HashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(message) => write!(f, "hash configuration error: {message}"),
            Self::Hashing(message) => write!(f, "password hashing failed: {message}"),
            Self::Task(error) => write!(f, "password hashing task failed: {error}"),
        }
    }
}

impl std::error::Error for HashError {}

/// Hash facade: `Hash::make`, `Hash::check`, `Hash::needs_rehash`.
/// `make`/`check` run on the blocking pool so the HTTP server is not blocked.
#[derive(Clone)]
pub struct Hash {
    driver: Arc<dyn HashDriver>,
}

impl Hash {
    pub fn new(driver: impl HashDriver) -> Self {
        Self {
            driver: Arc::new(driver),
        }
    }

    #[cfg(feature = "argon2id")]
    pub fn argon2id(config: Argon2idConfig) -> Result<Self, HashError> {
        Ok(Self::new(Argon2id::new(config)?))
    }

    #[cfg(feature = "bcrypt")]
    pub fn bcrypt(config: BcryptConfig) -> Result<Self, HashError> {
        Ok(Self::new(Bcrypt::new(config)?))
    }

    #[cfg(feature = "scrypt")]
    pub fn scrypt(config: ScryptConfig) -> Result<Self, HashError> {
        Ok(Self::new(Scrypt::new(config)?))
    }

    /// Hasher for the default driver of the application's `HashConfig`.
    pub fn from_config(config: &HashConfig) -> Result<Self, HashError> {
        Self::from_driver(config.default_driver().map_err(HashError::Configuration)?)
    }

    /// Hasher for one driver's settings, for example `&config.drivers["bcrypt"]`.
    pub fn from_driver(config: &HashDriverConfig) -> Result<Self, HashError> {
        match config {
            #[cfg(feature = "argon2id")]
            HashDriverConfig::Argon2id(config) => Self::argon2id(config.clone()),
            #[cfg(feature = "bcrypt")]
            HashDriverConfig::Bcrypt(config) => Self::bcrypt(config.clone()),
            #[cfg(feature = "scrypt")]
            HashDriverConfig::Scrypt(config) => Self::scrypt(config.clone()),
            #[cfg(not(any(feature = "argon2id", feature = "bcrypt", feature = "scrypt")))]
            _ => unreachable!("no hash driver is compiled in"),
        }
    }

    pub async fn make(&self, password: impl Into<String>) -> Result<String, HashError> {
        let driver = self.driver.clone();
        let password = password.into();
        tokio::task::spawn_blocking(move || driver.make(&password))
            .await
            .map_err(HashError::Task)?
    }

    pub async fn check(&self, password: impl Into<String>, hash: impl Into<String>) -> bool {
        let driver = self.driver.clone();
        let password = password.into();
        let hash = hash.into();
        tokio::task::spawn_blocking(move || {
            // Verify old hashes after the configured driver changes. Every driver still
            // checks cost limits before doing CPU/memory work.
            let algorithm = if hash.starts_with("$argon2id$") {
                "argon2id"
            } else if hash.starts_with("$scrypt$") {
                "scrypt"
            } else if hash.starts_with("$2b$")
                || hash.starts_with("$2a$")
                || hash.starts_with("$2y$")
            {
                "bcrypt"
            } else {
                return driver.check(&password, &hash);
            };
            if driver.algorithm() == algorithm {
                return driver.check(&password, &hash);
            }
            match algorithm {
                #[cfg(feature = "argon2id")]
                "argon2id" => Argon2id::new(Argon2idConfig::default())
                    .is_ok_and(|d| d.check(&password, &hash)),
                #[cfg(feature = "bcrypt")]
                "bcrypt" => {
                    Bcrypt::new(BcryptConfig::default()).is_ok_and(|d| d.check(&password, &hash))
                }
                #[cfg(feature = "scrypt")]
                "scrypt" => {
                    Scrypt::new(ScryptConfig::default()).is_ok_and(|d| d.check(&password, &hash))
                }
                _ => false,
            }
        })
        .await
        .unwrap_or(false)
    }

    pub fn needs_rehash(&self, hash: &str) -> bool {
        self.driver.needs_rehash(hash)
    }

    /// Whether `value` is already an encoded hash of a built-in algorithm
    /// (bcrypt, or an Argon2id or scrypt PHC string), whatever the configured
    /// driver. It checks the shape only, not that the hash verifies anything.
    pub fn is_hashed(value: &str) -> bool {
        const BCRYPT_ALPHABET: &[u8] =
            b"./ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        if value.len() > 512 {
            return false;
        }
        let bytes = value.as_bytes();
        let bcrypt = bytes.len() == 60
            && [b"$2a$", b"$2b$", b"$2y$"]
                .iter()
                .any(|prefix| bytes.starts_with(*prefix))
            && bytes[4..6].iter().all(u8::is_ascii_digit)
            && bytes[6] == b'$'
            && bytes[7..].iter().all(|byte| BCRYPT_ALPHABET.contains(byte));
        let phc = (value.starts_with("$argon2id$") || value.starts_with("$scrypt$"))
            && value.split('$').count() >= 5;
        bcrypt || phc
    }
}

pub mod prelude {
    #[cfg(feature = "argon2id")]
    pub use crate::Argon2idConfig;
    #[cfg(feature = "bcrypt")]
    pub use crate::BcryptConfig;
    #[cfg(feature = "scrypt")]
    pub use crate::ScryptConfig;
    pub use crate::{Hash, HashConfig, HashDriver, HashDriverConfig, HashError};
}
