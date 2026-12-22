use argon2::{
    Algorithm, Argon2, Params, Version,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};
use rand_core::OsRng;

use nakara_core::Setting;

use crate::driver::env_error;
use crate::{HashDriver, HashError};

/// Argon2id settings. Unset values use the argon2 crate's defaults
/// (`DEFAULT_MEMORY_KIB`, `DEFAULT_ITERATIONS`, `DEFAULT_PARALLELISM`).
/// Parameters are stored in the PHC string; old hashes still verify after
/// the parameters are raised, and are replaced after a successful login.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Argon2idConfig {
    pub memory_kib: Setting<u32>,
    pub iterations: Setting<u32>,
    pub parallelism: Setting<u32>,
}

impl Argon2idConfig {
    pub const DEFAULT_MEMORY_KIB: u32 = Params::DEFAULT_M_COST;
    pub const DEFAULT_ITERATIONS: u32 = Params::DEFAULT_T_COST;
    pub const DEFAULT_PARALLELISM: u32 = Params::DEFAULT_P_COST;

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// 8192..=262144.
    pub fn memory_kib(mut self, value: impl Into<Setting<u32>>) -> Self {
        self.memory_kib = value.into();
        self
    }

    /// 1..=10.
    pub fn iterations(mut self, value: impl Into<Setting<u32>>) -> Self {
        self.iterations = value.into();
        self
    }

    /// 1..=8.
    pub fn parallelism(mut self, value: impl Into<Setting<u32>>) -> Self {
        self.parallelism = value.into();
        self
    }

    pub(crate) fn validate(&self) -> Result<(), HashError> {
        self.params().map(|_| ())
    }

    fn params(&self) -> Result<Params, HashError> {
        params(
            self.memory_kib
                .resolve(Self::DEFAULT_MEMORY_KIB)
                .map_err(env_error)?,
            self.iterations
                .resolve(Self::DEFAULT_ITERATIONS)
                .map_err(env_error)?,
            self.parallelism
                .resolve(Self::DEFAULT_PARALLELISM)
                .map_err(env_error)?,
        )
    }
}

fn params(memory_kib: u32, iterations: u32, parallelism: u32) -> Result<Params, HashError> {
    // Prevent accidental settings from exhausting server memory/CPU.
    if !(8 * 1024..=256 * 1024).contains(&memory_kib)
        || !(1..=10).contains(&iterations)
        || !(1..=8).contains(&parallelism)
    {
        return Err(HashError::Configuration(
            "Argon2id requires memory 8192..=262144 KiB, iterations 1..=10, parallelism 1..=8"
                .into(),
        ));
    }
    Params::new(memory_kib, iterations, parallelism, None)
        .map_err(|error| HashError::Configuration(error.to_string()))
}

pub struct Argon2id {
    params: Params,
}

impl Argon2id {
    pub fn new(config: Argon2idConfig) -> Result<Self, HashError> {
        Ok(Self {
            params: config.params()?,
        })
    }

    fn supported(&self, hash: &PasswordHash<'_>) -> bool {
        if hash.algorithm.as_str() != "argon2id" || hash.version != Some(19) {
            return false;
        }
        // Hashes from untrusted sources must not request work beyond the limits.
        Params::try_from(hash).ok().is_some_and(|params| {
            (8 * 1024..=256 * 1024).contains(&params.m_cost())
                && (1..=10).contains(&params.t_cost())
                && (1..=8).contains(&params.p_cost())
                && params.output_len() == Some(32)
        })
    }
}

impl HashDriver for Argon2id {
    fn algorithm(&self) -> &'static str {
        "argon2id"
    }
    fn make(&self, password: &str) -> Result<String, HashError> {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params.clone())
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|error| HashError::Hashing(error.to_string()))
    }

    fn check(&self, password: &str, hash: &str) -> bool {
        if hash.len() > 512 {
            return false;
        }
        let Ok(parsed) = PasswordHash::new(hash) else {
            return false;
        };
        self.supported(&parsed)
            && Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
    }

    fn needs_rehash(&self, hash: &str) -> bool {
        if hash.len() > 512 {
            return true;
        }
        let Ok(parsed) = PasswordHash::new(hash) else {
            return true;
        };
        if !self.supported(&parsed) {
            return true;
        }
        Params::try_from(&parsed).map_or(true, |params| {
            params.m_cost() != self.params.m_cost()
                || params.t_cost() != self.params.t_cost()
                || params.p_cost() != self.params.p_cost()
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/argon2id.rs"]
mod tests;
