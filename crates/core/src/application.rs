use std::{fmt, sync::Arc};

use chrono_tz::Tz;

use crate::config::{Config, ConfigBuilder};
use crate::{BoxError, Configuration, Result, Setting};

const KEY_MIN_BYTES: usize = 32;
const KEY_TOO_SHORT: &str = "application key must contain at least 32 bytes";

/// Secret shared by framework services that need reversible encryption, such
/// as `nakara-crypt` and encrypted cookie sessions. The application chooses
/// how it is loaded (environment, secret manager, file, and so on).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ApplicationKey(Setting<String>);

impl ApplicationKey {
    pub fn new(value: impl Into<Setting<String>>) -> Self {
        Self(value.into())
    }

    /// Never log or return this value in an HTTP response.
    pub fn secret(&self) -> std::result::Result<&str, String> {
        let secret = self.0.required("application key")?;
        if secret.len() < KEY_MIN_BYTES {
            return Err(KEY_TOO_SHORT.into());
        }
        Ok(secret)
    }

    /// Like `secret`, but an unset key is accepted: only a service that needs
    /// the key asks for it.
    fn check(&self) -> std::result::Result<(), String> {
        match self.0.get().map_err(|error| error.to_string())? {
            Some(secret) if secret.len() < KEY_MIN_BYTES => Err(KEY_TOO_SHORT.into()),
            _ => Ok(()),
        }
    }
}

impl fmt::Debug for ApplicationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = match &self.0 {
            Setting::Unset => "Unset",
            Setting::Value(_) => "[REDACTED]",
            Setting::Invalid(_) => "Invalid",
        };
        f.debug_tuple("ApplicationKey").field(&state).finish()
    }
}

/// Settings of the application as a whole, loaded once by
/// `src/config/app.rs`: the key for reversible encryption and the timezone
/// that services working in local time (the scheduler) inherit. Nothing here
/// is specific to HTTP, so workers and schedulers read it too.
///
/// Neither value is required to load the config. An unset timezone means
/// `UTC`. An unset key fails only the service that needs it (`nakara-crypt`,
/// cookie sessions), so a scheduler without encryption runs without `APP_KEY`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplicationConfig {
    pub key: ApplicationKey,
    pub timezone: Setting<String>,
}

impl ApplicationConfig {
    pub const DEFAULT_TIMEZONE: &'static str = "UTC";

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    /// At least 32 random bytes. Never commit it.
    pub fn key(mut self, key: impl Into<Setting<String>>) -> Self {
        self.key = ApplicationKey::new(key);
        self
    }

    /// IANA timezone name, for example `Asia/Jakarta`. Defaults to `UTC`.
    /// Stored timestamps stay in UTC; this decides how services that work in
    /// local time read and show them.
    pub fn timezone(mut self, timezone: impl Into<Setting<String>>) -> Self {
        self.timezone = timezone.into();
        self
    }

    pub fn app_key(&self) -> &ApplicationKey {
        &self.key
    }

    pub fn timezone_value(&self) -> std::result::Result<Tz, String> {
        let name = self
            .timezone
            .resolve(Self::DEFAULT_TIMEZONE.into())
            .map_err(|error| error.to_string())?;
        name.parse::<Tz>()
            .map_err(|_| format!("timezone `{name}` is not a valid IANA timezone"))
    }

    /// The IANA name of `timezone_value`.
    pub fn timezone_name(&self) -> std::result::Result<&'static str, String> {
        self.timezone_value().map(|timezone| timezone.name())
    }
}

impl Configuration for ApplicationConfig {
    fn validate(&self) -> std::result::Result<(), String> {
        self.key.check()?;
        self.timezone_value().map(|_| ())
    }

    /// No key and `UTC`.
    fn fallback() -> Option<Self> {
        Some(Self::default())
    }
}

#[derive(Debug, Clone)]
pub struct Application {
    name: String,
    config: Config,
}
#[derive(Debug)]
pub struct ApplicationBuilder {
    name: String,
    config: ConfigBuilder,
}
impl Application {
    pub fn builder() -> ApplicationBuilder {
        ApplicationBuilder::default()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Configuration value registered by the application with
    /// `ApplicationBuilder::config`, loaded on first use.
    pub fn config<T: crate::Configuration>(&self) -> Result<Arc<T>> {
        self.config.get()
    }
    pub fn configs(&self) -> &Config {
        &self.config
    }
    pub async fn run(self) -> Result<()> {
        let application = crate::telemetry::redact_text(&self.name);
        tracing::info!(%application, "application ready");
        Ok(())
    }
}
impl Default for ApplicationBuilder {
    fn default() -> Self {
        Self {
            name: "nakara".into(),
            config: ConfigBuilder::default(),
        }
    }
}
impl ApplicationBuilder {
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
    /// Register the loader for one configuration type, for example
    /// `.config(config::database)`. Framework crates read it with
    /// `app.config::<DatabaseConfig>()`; the loader runs on first use, then
    /// `Configuration::validate` checks the value. A registered loader
    /// replaces the type's `Configuration::fallback`.
    pub fn config<T, E, F>(mut self, loader: F) -> Self
    where
        T: crate::Configuration,
        E: Into<BoxError>,
        F: Fn() -> std::result::Result<T, E> + Send + Sync + 'static,
    {
        self.config.register(loader);
        self
    }
    pub async fn build(self) -> Result<Application> {
        if self.name.trim().is_empty() {
            return Err(crate::FrameworkError::Configuration(
                "application name cannot be empty".into(),
            ));
        }
        // Missing `.env` is normal. dotenvy preserves OS environment values,
        // so deployment configuration always wins over a local file.
        dotenvy::dotenv().ok();
        let application = Application {
            name: self.name,
            config: self.config.build()?,
        };
        #[cfg(feature = "logging")]
        application.validate_logging()?;
        Ok(application)
    }
}

#[cfg(feature = "logging")]
impl Application {
    /// Validates logging during bootstrap. Installation happens just before a
    /// console command starts, avoiding a global tracing side effect for an
    /// Application embedded in another Rust process or a test harness.
    pub fn validate_logging(&self) -> Result<()> {
        let config = self.config::<nakara_logging::LoggingConfig>()?;
        nakara_logging::validate(&config)
            .map_err(|error| crate::FrameworkError::Configuration(format!("logging: {error}")))
    }

    /// Installs the configured subscriber, with timestamps in the timezone of
    /// `ApplicationConfig`. A subscriber already installed by an embedding
    /// process is accepted by `nakara-logging`.
    pub fn init_logging(&self) -> Result<()> {
        let config = self.config::<nakara_logging::LoggingConfig>()?;
        let timezone = self
            .config::<ApplicationConfig>()?
            .timezone_value()
            .map_err(crate::FrameworkError::Configuration)?;
        nakara_logging::init(&config, timezone)
            .map_err(|error| crate::FrameworkError::Configuration(format!("logging: {error}")))
    }
}

#[cfg(feature = "logging")]
impl crate::Configuration for nakara_logging::LoggingConfig {
    fn fallback() -> Option<Self> {
        Some(Self::default())
    }
}

#[cfg(test)]
#[path = "../tests/unit/application.rs"]
mod tests;
