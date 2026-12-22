use rand_core::OsRng;
use scrypt::{
    Params, Scrypt as ScryptAlgorithm,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};

use nakara_core::Setting;

use crate::driver::env_error;
use crate::{HashDriver, HashError};

/// Scrypt settings. Unset values use the scrypt crate's recommended
/// parameters (`DEFAULT_LOG_N`, `DEFAULT_R`, `DEFAULT_P`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScryptConfig {
    pub log_n: Setting<u8>,
    pub r: Setting<u32>,
    pub p: Setting<u32>,
}

impl ScryptConfig {
    pub const DEFAULT_LOG_N: u8 = Params::RECOMMENDED_LOG_N;
    pub const DEFAULT_R: u32 = Params::RECOMMENDED_R;
    pub const DEFAULT_P: u32 = Params::RECOMMENDED_P;

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// 14..=18.
    pub fn log_n(mut self, value: impl Into<Setting<u8>>) -> Self {
        self.log_n = value.into();
        self
    }

    /// 1..=16.
    pub fn r(mut self, value: impl Into<Setting<u32>>) -> Self {
        self.r = value.into();
        self
    }

    /// 1..=4.
    pub fn p(mut self, value: impl Into<Setting<u32>>) -> Self {
        self.p = value.into();
        self
    }

    pub(crate) fn validate(&self) -> Result<(), HashError> {
        self.params().map(|_| ())
    }

    fn params(&self) -> Result<Params, HashError> {
        params(
            self.log_n.resolve(Self::DEFAULT_LOG_N).map_err(env_error)?,
            self.r.resolve(Self::DEFAULT_R).map_err(env_error)?,
            self.p.resolve(Self::DEFAULT_P).map_err(env_error)?,
        )
    }
}

fn params(log_n: u8, r: u32, p: u32) -> Result<Params, HashError> {
    // Bounded to <= 256 MiB (N * r * 128) and a small CPU multiplier.
    let memory = (1_u64.checked_shl(log_n as u32).unwrap_or(u64::MAX))
        .saturating_mul(r as u64)
        .saturating_mul(128);
    if !(14..=18).contains(&log_n)
        || !(1..=16).contains(&r)
        || !(1..=4).contains(&p)
        || memory > 256 * 1024 * 1024
    {
        return Err(HashError::Configuration(
            "scrypt requires log_n 14..=18, r 1..=16, p 1..=4, memory <= 256 MiB".into(),
        ));
    }
    Params::new(log_n, r, p, 32).map_err(|error| HashError::Configuration(error.to_string()))
}

pub struct Scrypt {
    params: Params,
}

impl Scrypt {
    pub fn new(config: ScryptConfig) -> Result<Self, HashError> {
        Ok(Self {
            params: config.params()?,
        })
    }

    fn supported(hash: &PasswordHash<'_>) -> Option<Params> {
        if hash.algorithm.as_str() != "scrypt"
            || hash.version.is_some()
            || hash.hash.as_ref()?.len() != 32
        {
            return None;
        }
        let params = Params::try_from(hash).ok()?;
        self::params(params.log_n(), params.r(), params.p()).ok()?;
        Some(params)
    }
}

impl HashDriver for Scrypt {
    fn algorithm(&self) -> &'static str {
        "scrypt"
    }

    fn make(&self, password: &str) -> Result<String, HashError> {
        let salt = SaltString::generate(&mut OsRng);
        ScryptAlgorithm
            .hash_password_customized(password.as_bytes(), None, None, self.params, &salt)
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
        Self::supported(&parsed).is_some()
            && ScryptAlgorithm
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
        Self::supported(&parsed).is_none_or(|params| {
            params.log_n() != self.params.log_n()
                || params.r() != self.params.r()
                || params.p() != self.params.p()
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/scrypt.rs"]
mod tests;
