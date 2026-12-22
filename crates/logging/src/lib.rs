//! Logging setup. The application chooses the level, the format, and the
//! color in `src/config/logging.rs` (`LOG_LEVEL`, `LOG_FORMAT`, `LOG_COLOR`);
//! the timezone of the timestamps is the one of `ApplicationConfig`.

mod format;

use std::{io::IsTerminal, str::FromStr};

use chrono_tz::Tz;
use tracing::Subscriber;
use tracing_subscriber::{
    EnvFilter, fmt::MakeWriter, layer::SubscriberExt, util::SubscriberInitExt,
};

use format::{Clock, Compact, RequestIds};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// How a log line looks.
///
/// - `Compact`: one short line per event, for reading in a terminal.
/// - `Pretty`: multi-line events with source location, for local debugging.
/// - `Json`: one JSON object per line, for log collectors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LogFormat {
    #[default]
    Compact,
    Pretty,
    Json,
}

impl FromStr for LogFormat {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "compact" => Ok(Self::Compact),
            "pretty" => Ok(Self::Pretty),
            "json" => Ok(Self::Json),
            _ => Err("must be compact, pretty, or json"),
        }
    }
}

/// Whether log lines carry ANSI colors. `Auto` colors only when standard
/// output is a terminal and `NO_COLOR` is not set. `Json` is never colored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LogColor {
    #[default]
    Auto,
    Always,
    Never,
}

impl LogColor {
    fn enabled(self) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Auto => std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        }
    }
}

impl FromStr for LogColor {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "always" => Ok(Self::Always),
            "never" => Ok(Self::Never),
            _ => Err("must be auto, always, or never"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggingConfig {
    /// Level and per-target directives, for example
    /// `info,nakara_database=warn`.
    pub filter: String,
    pub format: LogFormat,
    pub color: LogColor,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            filter: "info".into(),
            format: LogFormat::default(),
            color: LogColor::default(),
        }
    }
}

/// Installs the process-global subscriber. Timestamps use `timezone`.
pub fn init(
    config: &LoggingConfig,
    timezone: Tz,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let subscriber = build(config, timezone, std::io::stdout)?;
    // A process owns one global subscriber. Tests and embedders may build
    // more than one Application, so an installed subscriber is not a
    // bootstrap failure. Parsing the filter above still rejects invalid
    // logging configuration before lifecycle work starts.
    let _ = subscriber.try_init();
    Ok(())
}

/// Parses a logging configuration without installing a process-global
/// subscriber. `ApplicationBuilder` uses this during bootstrap so malformed
/// logging settings fail before a command lifecycle starts.
pub fn validate(config: &LoggingConfig) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _ = filter(config)?;
    Ok(())
}

fn filter(config: &LoggingConfig) -> Result<EnvFilter, BoxError> {
    Ok(EnvFilter::try_new(&config.filter)?)
}

fn build<W>(
    config: &LoggingConfig,
    timezone: Tz,
    writer: W,
) -> Result<Box<dyn Subscriber + Send + Sync>, BoxError>
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    use tracing_subscriber::fmt;

    let registry = tracing_subscriber::registry()
        .with(filter(config)?)
        .with(RequestIds);
    let ansi = config.color.enabled();
    Ok(match config.format {
        LogFormat::Compact => Box::new(
            registry.with(
                fmt::layer()
                    .event_format(Compact::new(Clock::short(timezone)))
                    .with_writer(writer)
                    .with_ansi(ansi),
            ),
        ),
        LogFormat::Pretty => Box::new(
            registry.with(
                fmt::layer()
                    .pretty()
                    .with_timer(Clock::long(timezone))
                    .with_writer(writer)
                    .with_ansi(ansi),
            ),
        ),
        LogFormat::Json => Box::new(
            registry.with(
                fmt::layer()
                    .json()
                    .with_timer(Clock::long(timezone))
                    .with_writer(writer),
            ),
        ),
    })
}

pub mod prelude {
    pub use crate::{LogColor, LogFormat, LoggingConfig, init, validate};
}
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
