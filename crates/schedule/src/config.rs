use std::{collections::BTreeMap, time::Duration};

use chrono_tz::Tz;
use nakara_core::{Configuration, Setting};

/// Scheduler settings loaded by the application (`src/config/schedule.rs`).
/// The scheduler itself never reads environment variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleConfig {
    timezone: Setting<String>,
    store: Setting<String>,
    pub stores: BTreeMap<String, ScheduleStoreConfig>,
    lease_seconds: Setting<u64>,
    occurrence_seconds: Setting<u64>,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self::new("array").store("array", ScheduleStoreConfig::Memory)
    }
}

impl ScheduleConfig {
    pub const DEFAULT_TIMEZONE: &'static str = "UTC";
    pub const DEFAULT_LEASE_SECONDS: u64 = 60;
    pub const DEFAULT_OCCURRENCE_SECONDS: u64 = 86_400;

    pub fn new(store: impl Into<Setting<String>>) -> Self {
        Self {
            timezone: Setting::Unset,
            store: store.into(),
            stores: BTreeMap::new(),
            lease_seconds: Setting::Unset,
            occurrence_seconds: Setting::Unset,
        }
    }

    /// Default IANA timezone inherited by tasks without an override.
    pub fn timezone(mut self, timezone: impl Into<Setting<String>>) -> Self {
        self.timezone = timezone.into();
        self
    }

    pub fn store(
        mut self,
        name: impl Into<String>,
        config: impl Into<ScheduleStoreConfig>,
    ) -> Self {
        self.stores.insert(name.into(), config.into());
        self
    }

    /// Overlap lease TTL, renewed every third of this interval. Default 60s.
    pub fn lease_seconds(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.lease_seconds = seconds.into();
        self
    }

    /// Retention of one-server occurrence claims. Default 24h.
    pub fn occurrence_seconds(mut self, seconds: impl Into<Setting<u64>>) -> Self {
        self.occurrence_seconds = seconds.into();
        self
    }

    pub fn timezone_name(&self) -> Result<String, String> {
        let timezone = self
            .timezone
            .resolve(Self::DEFAULT_TIMEZONE.into())
            .map_err(|error| error.to_string())?;
        timezone
            .parse::<Tz>()
            .map(|_| timezone.clone())
            .map_err(|_| format!("timezone `{timezone}` is not a valid IANA timezone"))
    }

    pub fn timezone_value(&self) -> Result<Tz, String> {
        self.timezone_name()?
            .parse()
            .map_err(|_| "timezone validation changed unexpectedly".into())
    }

    pub fn store_name(&self) -> Result<&str, String> {
        let name = self.store.required("store")?;
        if !is_name(name) {
            return Err(format!("store `{name}` must use a-z, 0-9, _ or -"));
        }
        if !self.stores.contains_key(name) {
            return Err(format!("default schedule store `{name}` is not defined"));
        }
        Ok(name)
    }

    pub fn lease_ttl(&self) -> Result<Duration, String> {
        let seconds = self
            .lease_seconds
            .resolve(Self::DEFAULT_LEASE_SECONDS)
            .map_err(|error| error.to_string())?;
        if seconds < 3 {
            return Err("lease_seconds must be at least 3".into());
        }
        Ok(Duration::from_secs(seconds))
    }

    pub fn occurrence_ttl(&self) -> Result<Duration, String> {
        let seconds = self
            .occurrence_seconds
            .resolve(Self::DEFAULT_OCCURRENCE_SECONDS)
            .map_err(|error| error.to_string())?;
        if seconds < 60 {
            return Err("occurrence_seconds must be at least 60".into());
        }
        Ok(Duration::from_secs(seconds))
    }
}

impl Configuration for ScheduleConfig {
    fn validate(&self) -> Result<(), String> {
        self.timezone_name()?;
        self.store_name()?;
        self.lease_ttl()?;
        self.occurrence_ttl()?;
        for (name, store) in &self.stores {
            if !is_name(name) {
                return Err(format!("store name `{name}` must use a-z, 0-9, _ or -"));
            }
            store
                .validate()
                .map_err(|error| format!("store `{name}`: {error}"))?;
        }
        Ok(())
    }

    fn fallback() -> Option<Self> {
        Some(Self::default())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduleStoreConfig {
    Memory,
    #[cfg(feature = "redis")]
    Redis(RedisScheduleStoreConfig),
    Custom(String),
}

impl ScheduleStoreConfig {
    pub fn kind(&self) -> &str {
        match self {
            Self::Memory => "array",
            #[cfg(feature = "redis")]
            Self::Redis(_) => "redis",
            Self::Custom(kind) => kind,
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Memory => Ok(()),
            #[cfg(feature = "redis")]
            Self::Redis(config) => config.validate(),
            Self::Custom(kind) if is_name(kind) && !built_in_kind(kind) => Ok(()),
            Self::Custom(kind) => Err(format!(
                "custom kind `{kind}` must be a valid name other than array or redis"
            )),
        }
    }
}

#[cfg(feature = "redis")]
impl From<RedisScheduleStoreConfig> for ScheduleStoreConfig {
    fn from(value: RedisScheduleStoreConfig) -> Self {
        Self::Redis(value)
    }
}

/// Redis connection and key namespace for distributed scheduler state.
#[cfg(feature = "redis")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedisScheduleStoreConfig {
    connection: Setting<String>,
    namespace: Setting<String>,
}

#[cfg(feature = "redis")]
impl RedisScheduleStoreConfig {
    pub const DEFAULT_NAMESPACE: &'static str = "nakara_schedule";

    pub fn new() -> Self {
        Self::default()
    }

    pub fn connection(mut self, connection: impl Into<Setting<String>>) -> Self {
        self.connection = connection.into();
        self
    }

    pub fn namespace(mut self, namespace: impl Into<Setting<String>>) -> Self {
        self.namespace = namespace.into();
        self
    }

    pub fn connection_name(&self) -> Result<Option<&str>, String> {
        let connection = self.connection.get().map_err(|error| error.to_string())?;
        if connection.is_some_and(|name| !is_name(name)) {
            return Err("connection must use a-z, 0-9, _ or -".into());
        }
        Ok(connection.map(String::as_str))
    }

    pub fn namespace_name(&self) -> Result<String, String> {
        let namespace = self
            .namespace
            .resolve(Self::DEFAULT_NAMESPACE.into())
            .map_err(|error| error.to_string())?;
        if namespace.is_empty() || !namespace.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("namespace must be non-empty printable ASCII without spaces".into());
        }
        Ok(namespace)
    }

    fn validate(&self) -> Result<(), String> {
        self.connection_name()?;
        self.namespace_name().map(|_| ())
    }
}

pub(crate) fn built_in_kind(kind: &str) -> bool {
    kind == "array" || (cfg!(feature = "redis") && kind == "redis")
}

fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
