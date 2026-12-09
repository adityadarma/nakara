use crate::env::{EnvError, StringVar, Var};

/// One optional value in a framework config: not set (the framework default
/// applies), a value, or an env variable that failed to parse. Config
/// builders take `impl Into<Setting<T>>`, so the application can pass a
/// value, an `Option`, or an env reader directly:
///
/// ```ignore
/// BcryptConfig::new().cost(12);
/// BcryptConfig::new().cost(env::parse("HASH_BCRYPT_COST")); // unset env -> default
/// ```
///
/// An invalid env value is kept as `Invalid` and reported when the config
/// is validated, with the variable name but without its value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Setting<T> {
    #[default]
    Unset,
    Value(T),
    Invalid(EnvError),
}

impl<T> Setting<T> {
    /// The value, `None` when unset, or the env error.
    pub fn get(&self) -> Result<Option<&T>, EnvError> {
        match self {
            Self::Unset => Ok(None),
            Self::Value(value) => Ok(Some(value)),
            Self::Invalid(error) => Err(error.clone()),
        }
    }

    /// Converts the value, for example seconds into a `Duration`.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Setting<U> {
        match self {
            Self::Unset => Setting::Unset,
            Self::Value(value) => Setting::Value(f(value)),
            Self::Invalid(error) => Setting::Invalid(error),
        }
    }

    /// The value, or an error naming `field` when unset.
    pub fn required(&self, field: &str) -> Result<&T, String> {
        self.get()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("{field} is required"))
    }

    /// The value, or `default` when unset.
    pub fn resolve(&self, default: T) -> Result<T, EnvError>
    where
        T: Clone,
    {
        Ok(self.get()?.cloned().unwrap_or(default))
    }
}

impl<T> From<T> for Setting<T> {
    fn from(value: T) -> Self {
        Self::Value(value)
    }
}

impl<T> From<Option<T>> for Setting<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Unset, Self::Value)
    }
}

impl<T> From<Result<Option<T>, EnvError>> for Setting<T> {
    fn from(value: Result<Option<T>, EnvError>) -> Self {
        match value {
            Ok(value) => value.into(),
            Err(error) => Self::Invalid(error),
        }
    }
}

/// For readers finished with `default` or `required`, for example
/// `env::string("AUTH_GUARD").default("api")`.
impl<T> From<Result<T, EnvError>> for Setting<T> {
    fn from(value: Result<T, EnvError>) -> Self {
        match value {
            Ok(value) => Self::Value(value),
            Err(error) => Self::Invalid(error),
        }
    }
}

impl<T> From<Var<T>> for Setting<T> {
    /// An unset variable leaves the setting unset.
    fn from(var: Var<T>) -> Self {
        var.optional().into()
    }
}

impl From<StringVar> for Setting<String> {
    fn from(var: StringVar) -> Self {
        var.optional().into()
    }
}

impl From<&str> for Setting<String> {
    fn from(value: &str) -> Self {
        Self::Value(value.to_owned())
    }
}
#[cfg(test)]
#[path = "../tests/unit/setting.rs"]
mod tests;
