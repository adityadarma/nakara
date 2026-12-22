use nakara::core::env::{self, EnvError};
use nakara::logging::{LogColor, LogFormat, LoggingConfig};

pub fn logging() -> Result<LoggingConfig, EnvError> {
    Ok(LoggingConfig {
        filter: env::string("LOG_LEVEL").default("info")?,
        format: env::parse("LOG_FORMAT").default(LogFormat::Compact)?,
        color: env::parse("LOG_COLOR").default(LogColor::Auto)?,
    })
}
