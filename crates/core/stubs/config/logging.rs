//! Logging settings, read from the environment.

use nakara::core::env::{self, EnvError};
use nakara::logging::{LogColor, LogFormat, LoggingConfig};

/// How the application writes its log.
///
/// - `LOG_LEVEL`: a level, optionally followed by per-target directives, for
///   example `info,nakara_database=warn`. Defaults to `info`.
/// - `LOG_FORMAT`: `compact` (one short line, the default), `pretty`
///   (multi-line, for debugging), or `json` (one object per line, for log
///   collectors).
/// - `LOG_COLOR`: `auto` (the default, colors only on a terminal), `always`,
///   or `never`.
///
/// Timestamps use `APP_TIMEZONE`.
pub fn logging() -> Result<LoggingConfig, EnvError> {
    Ok(LoggingConfig {
        filter: env::string("LOG_LEVEL").default("info")?,
        format: env::parse("LOG_FORMAT").default(LogFormat::Compact)?,
        color: env::parse("LOG_COLOR").default(LogColor::Auto)?,
    })
}
