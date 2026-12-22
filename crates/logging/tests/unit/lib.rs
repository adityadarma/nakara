// Compiled as a child module to retain access to crate-private details.
use std::{
    io::Write,
    sync::{Arc, Mutex},
};

use super::*;

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Sink {
    type Writer = Sink;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

impl Sink {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

fn capture(config: &LoggingConfig, run: impl FnOnce()) -> String {
    let sink = Sink::default();
    let subscriber = build(config, chrono_tz::Asia::Jakarta, sink.clone()).unwrap();
    tracing::subscriber::with_default(subscriber, run);
    sink.text()
}

fn config(format: LogFormat) -> LoggingConfig {
    LoggingConfig {
        format,
        color: LogColor::Never,
        ..Default::default()
    }
}

fn request_event(status: u16) {
    tracing::info!(
        target: "nakara_http::request",
        http_method = "GET",
        request_target = "/api/me",
        status,
        duration_ms = 3u64,
        "request completed"
    );
}

#[test]
fn default_config_is_compact_info() {
    let config = LoggingConfig::default();
    assert_eq!(config.filter, "info");
    assert_eq!(config.format, LogFormat::Compact);
    assert_eq!(config.color, LogColor::Auto);
}

#[test]
fn formats_and_colors_parse_case_insensitively() {
    assert_eq!("Compact".parse(), Ok(LogFormat::Compact));
    assert_eq!("PRETTY".parse(), Ok(LogFormat::Pretty));
    assert_eq!("json".parse(), Ok(LogFormat::Json));
    assert_eq!("always".parse(), Ok(LogColor::Always));
    assert!("text".parse::<LogFormat>().is_err());
    assert!("sometimes".parse::<LogColor>().is_err());
}

#[test]
fn invalid_filter_does_not_install_a_subscriber() {
    let config = LoggingConfig {
        filter: "[".into(),
        ..Default::default()
    };
    assert!(validate(&config).is_err());
    assert!(init(&config, chrono_tz::UTC).is_err());
}

#[test]
fn compact_draws_a_request_on_one_line_with_a_short_id() {
    let output = capture(&config(LogFormat::Compact), || {
        let span = tracing::error_span!(
            target: "nakara_http::request",
            "http.request",
            correlation_id = "cc0c4bfd-1111-4222-8333-444455556666"
        );
        span.in_scope(|| request_event(200));
    });
    let line = output.trim_end();
    assert_eq!(output.lines().count(), 1, "{output}");
    assert!(
        line.contains(" INFO  GET /api/me 200 3ms id=cc0c4bfd"),
        "{line}"
    );
    assert!(!line.contains("correlation_id"), "{line}");
    assert!(!line.contains("nakara_http::request"), "{line}");
    let time = &line[..8];
    assert!(
        time.chars().enumerate().all(|(index, character)| {
            if index == 2 || index == 5 {
                character == ':'
            } else {
                character.is_ascii_digit()
            }
        }),
        "{line}"
    );
}

#[test]
fn compact_shows_the_target_and_id_of_other_events() {
    let output = capture(&config(LogFormat::Compact), || {
        let span = tracing::error_span!(
            target: "nakara_http::request",
            "http.request",
            correlation_id = "3589c3f2-1111-4222-8333-444455556666"
        );
        span.in_scope(|| tracing::error!(message = "database unavailable"));
    });
    assert!(output.contains("ERROR "), "{output}");
    assert!(output.contains("database unavailable"), "{output}");
    assert!(output.trim_end().ends_with("id=3589c3f2"), "{output}");
}

#[test]
fn compact_has_no_id_outside_a_request() {
    let output = capture(&config(LogFormat::Compact), || {
        tracing::warn!("disk almost full")
    });
    assert!(output.contains("WARN  "), "{output}");
    assert!(output.contains("disk almost full"), "{output}");
    assert!(!output.contains("id="), "{output}");
}

#[test]
fn colors_only_when_asked() {
    let plain = capture(&config(LogFormat::Compact), || request_event(200));
    assert!(!plain.contains('\x1b'), "{plain:?}");
    let colored = capture(
        &LoggingConfig {
            color: LogColor::Always,
            ..config(LogFormat::Compact)
        },
        || request_event(200),
    );
    assert!(colored.contains("\x1b[32m"), "{colored:?}");
}

#[test]
fn json_keeps_the_full_id_and_never_colors() {
    let output = capture(
        &LoggingConfig {
            color: LogColor::Always,
            ..config(LogFormat::Json)
        },
        || {
            let span = tracing::error_span!(
                target: "nakara_http::request",
                "http.request",
                correlation_id = "cc0c4bfd-1111-4222-8333-444455556666"
            );
            span.in_scope(|| request_event(200));
        },
    );
    assert!(!output.contains('\x1b'), "{output:?}");
    let value: serde_json::Value = serde_json::from_str(output.trim_end()).unwrap();
    assert_eq!(value["fields"]["status"], 200);
    assert_eq!(value["fields"]["request_target"], "/api/me");
    assert_eq!(
        value["span"]["correlation_id"],
        "cc0c4bfd-1111-4222-8333-444455556666"
    );
    assert!(
        value["timestamp"].as_str().unwrap().ends_with("+07:00"),
        "{value}"
    );
}

#[test]
fn pretty_writes_a_multi_line_event() {
    let output = capture(&config(LogFormat::Pretty), || request_event(200));
    assert!(output.lines().count() > 1, "{output}");
    assert!(output.contains("request completed"), "{output}");
}

#[test]
fn directives_silence_one_target() {
    let config = LoggingConfig {
        filter: "info,quiet_target=error".into(),
        ..config(LogFormat::Compact)
    };
    let output = capture(&config, || {
        tracing::info!(target: "quiet_target", "hidden");
        tracing::info!(target: "loud_target", "shown");
    });
    assert!(!output.contains("hidden"), "{output}");
    assert!(output.contains("shown"), "{output}");
}
