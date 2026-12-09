#[derive(Debug, Clone)]
pub struct LoggingConfig {
    pub filter: String,
    pub json: bool,
}
impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            filter: "info".into(),
            json: false,
        }
    }
}
pub fn init(config: &LoggingConfig) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let filter = filter(config)?;
    let subscriber = tracing_subscriber::fmt().with_env_filter(filter);
    if config.json {
        // A process owns one global subscriber. Tests and embedders may build
        // more than one Application, so an installed subscriber is not a
        // bootstrap failure. Parsing the filter above still rejects invalid
        // logging configuration before lifecycle work starts.
        let _ = subscriber.json().try_init();
    } else {
        let _ = subscriber.try_init();
    }
    Ok(())
}

/// Parses a logging configuration without installing a process-global
/// subscriber. `ApplicationBuilder` uses this during bootstrap so malformed
/// logging settings fail before a command lifecycle starts.
pub fn validate(config: &LoggingConfig) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _ = filter(config)?;
    Ok(())
}

fn filter(
    config: &LoggingConfig,
) -> Result<tracing_subscriber::EnvFilter, Box<dyn std::error::Error + Send + Sync>> {
    Ok(tracing_subscriber::EnvFilter::try_new(&config.filter)?)
}
pub mod prelude {
    pub use crate::{LoggingConfig, init, validate};
}
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
