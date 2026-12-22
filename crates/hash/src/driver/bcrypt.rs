use std::str::FromStr;

use bcrypt::HashParts;

use nakara_core::Setting;

use crate::driver::env_error;
use crate::{HashDriver, HashError};

/// Bcrypt settings. An unset cost uses `BcryptConfig::DEFAULT_COST`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BcryptConfig {
    pub cost: Setting<u32>,
}

impl BcryptConfig {
    pub const DEFAULT_COST: u32 = bcrypt::DEFAULT_COST;

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// 10..=14.
    pub fn cost(mut self, cost: impl Into<Setting<u32>>) -> Self {
        self.cost = cost.into();
        self
    }

    pub(crate) fn validate(&self) -> Result<(), HashError> {
        self.resolve().map(|_| ())
    }

    fn resolve(&self) -> Result<u32, HashError> {
        let cost = self.cost.resolve(Self::DEFAULT_COST).map_err(env_error)?;
        // Bcrypt cost > 14 is easily abused on shared HTTP workers.
        if !(10..=14).contains(&cost) {
            return Err(HashError::Configuration(
                "bcrypt cost must be 10..=14".into(),
            ));
        }
        Ok(cost)
    }
}

pub struct Bcrypt {
    cost: u32,
}

impl Bcrypt {
    pub fn new(config: BcryptConfig) -> Result<Self, HashError> {
        Ok(Self {
            cost: config.resolve()?,
        })
    }

    fn valid_hash(hash: &str) -> Option<HashParts> {
        if hash.len() != 60
            || !["$2b$", "$2a$", "$2y$"]
                .iter()
                .any(|prefix| hash.starts_with(prefix))
        {
            return None;
        }
        let parts = HashParts::from_str(hash).ok()?;
        (10..=14).contains(&parts.get_cost()).then_some(parts)
    }
}

impl HashDriver for Bcrypt {
    fn algorithm(&self) -> &'static str {
        "bcrypt"
    }

    fn make(&self, password: &str) -> Result<String, HashError> {
        // Standard bcrypt truncates after 72 bytes. Refuse rather than accept equivalent passwords.
        if password.len() > 72 {
            return Err(HashError::Hashing(
                "bcrypt passwords may not exceed 72 bytes".into(),
            ));
        }
        bcrypt::hash(password, self.cost).map_err(|error| HashError::Hashing(error.to_string()))
    }

    fn check(&self, password: &str, hash: &str) -> bool {
        password.len() <= 72
            && Self::valid_hash(hash).is_some()
            && bcrypt::verify(password, hash).unwrap_or(false)
    }

    fn needs_rehash(&self, hash: &str) -> bool {
        Self::valid_hash(hash).is_none_or(|parts| parts.get_cost() != self.cost)
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/bcrypt.rs"]
mod tests;
