//! Environment readers for the application's config files.
//!
//! These helpers only read and parse values; the framework validates the
//! resulting config through `Configuration::validate`. Errors name the
//! variable but never include its value, so secrets do not reach logs.
//!
//! ```ignore
//! use nakara::core::env;
//! let secret = env::required("JWT_SECRET")?;
//! let issuer = env::string("JWT_ISSUER").default("app")?;
//! let ttl: u64 = env::parse("JWT_ACCESS_TTL").default(900)?;
//! let port: Option<u16> = env::parse("DB_PORT").optional()?;
//! ```

use std::{
    env::VarError,
    fmt::{self, Display, Formatter},
    str::FromStr,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvError {
    name: String,
    message: String,
}

impl EnvError {
    /// `message` follows the variable name, for example
    /// `EnvError::invalid("HASH_DRIVER", "must be argon2id, bcrypt, or scrypt")`.
    /// Do not include the variable's value.
    pub fn invalid(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Display for EnvError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.name, self.message)
    }
}

impl std::error::Error for EnvError {}

/// A variable read with `parse`. Finish it with `required`, `optional`, or `default`.
pub struct Var<T> {
    name: String,
    value: Result<Option<T>, EnvError>,
}

impl<T> Var<T> {
    pub fn required(self) -> Result<T, EnvError> {
        self.value?
            .ok_or_else(|| EnvError::invalid(self.name, "is required"))
    }

    pub fn optional(self) -> Result<Option<T>, EnvError> {
        self.value
    }

    /// `value` is used only when the variable is not set; an invalid value is an error.
    pub fn default(self, value: T) -> Result<T, EnvError> {
        Ok(self.value?.unwrap_or(value))
    }
}

/// A variable read with `string`. Finish it with `required`, `optional`, or `default`.
pub struct StringVar(Var<String>);

impl StringVar {
    pub fn required(self) -> Result<String, EnvError> {
        self.0.required()
    }

    pub fn optional(self) -> Result<Option<String>, EnvError> {
        self.0.optional()
    }

    pub fn default(self, value: impl Into<String>) -> Result<String, EnvError> {
        Ok(self.0.value?.unwrap_or_else(|| value.into()))
    }
}

pub fn string(name: &str) -> StringVar {
    StringVar(Var {
        name: name.to_owned(),
        value: lookup(name),
    })
}

/// Parses with `FromStr`. `bool` accepts only `true` and `false`.
/// The parse error message is shown, so custom `FromStr` errors must not
/// repeat the input; the standard library's errors do not.
pub fn parse<T>(name: &str) -> Var<T>
where
    T: FromStr,
    T::Err: Display,
{
    Var {
        name: name.to_owned(),
        value: lookup(name).and_then(|raw| parse_value(name, raw)),
    }
}

pub fn required(name: &str) -> Result<String, EnvError> {
    string(name).required()
}

pub fn optional(name: &str) -> Result<Option<String>, EnvError> {
    string(name).optional()
}

fn lookup(name: &str) -> Result<Option<String>, EnvError> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(EnvError::invalid(name, "must contain valid UTF-8")),
    }
}

fn parse_value<T>(name: &str, raw: Option<String>) -> Result<Option<T>, EnvError>
where
    T: FromStr,
    T::Err: Display,
{
    raw.map(|value| {
        value
            .parse()
            .map_err(|error| EnvError::invalid(name, format!("is invalid: {error}")))
    })
    .transpose()
}
#[cfg(test)]
#[path = "../tests/unit/env.rs"]
mod tests;
