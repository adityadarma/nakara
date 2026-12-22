//! The `compact` line format and the pieces it needs: a clock in the
//! application timezone and the request ID taken from the enclosing span.

use std::fmt;

use chrono::Utc;
use chrono_tz::Tz;
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id},
};
use tracing_subscriber::{
    fmt::{FmtContext, FormatEvent, FormatFields, format::Writer, time::FormatTime},
    layer::{Context, Layer},
    registry::LookupSpan,
};

/// Target of the request completion event. Must equal
/// `nakara_http::request::REQUEST_EVENTS`.
const REQUEST_EVENTS: &str = "nakara_http::request";
const CORRELATION_ID: &str = "correlation_id";
const SHORT_ID_CHARS: usize = 8;

/// Time of day for `compact`, full RFC 3339 with offset for `pretty` and
/// `json`, both in the application timezone.
#[derive(Clone, Copy)]
pub(crate) struct Clock {
    timezone: Tz,
    pattern: &'static str,
}

impl Clock {
    pub(crate) fn short(timezone: Tz) -> Self {
        Self {
            timezone,
            pattern: "%H:%M:%S",
        }
    }

    pub(crate) fn long(timezone: Tz) -> Self {
        Self {
            timezone,
            pattern: "%Y-%m-%dT%H:%M:%S%.3f%:z",
        }
    }
}

impl FormatTime for Clock {
    fn format_time(&self, writer: &mut Writer<'_>) -> fmt::Result {
        write!(
            writer,
            "{}",
            Utc::now()
                .with_timezone(&self.timezone)
                .format(self.pattern)
        )
    }
}

/// Keeps the `correlation_id` of a span so `compact` can print it on every
/// event inside that span without parsing formatted fields.
pub(crate) struct RequestIds;

struct RequestId(String);

impl<S> Layer<S> for RequestIds
where
    S: Subscriber + for<'span> LookupSpan<'span>,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let mut visitor = IdVisitor(None);
        attributes.record(&mut visitor);
        if let (Some(value), Some(span)) = (visitor.0, context.span(id)) {
            span.extensions_mut().insert(RequestId(value));
        }
    }
}

struct IdVisitor(Option<String>);

impl Visit for IdVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == CORRELATION_ID {
            self.0 = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == CORRELATION_ID {
            self.0 = Some(format!("{value:?}"));
        }
    }
}

/// Fields of the request completion event.
#[derive(Default)]
struct RequestLine {
    method: Option<String>,
    target: Option<String>,
    status: Option<u64>,
    duration_ms: Option<u64>,
}

impl Visit for RequestLine {
    fn record_u64(&mut self, field: &Field, value: u64) {
        match field.name() {
            "status" => self.status = Some(value),
            "duration_ms" => self.duration_ms = Some(value),
            _ => {}
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "http_method" => self.method = Some(value.to_owned()),
            "request_target" => self.target = Some(value.to_owned()),
            _ => {}
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        match field.name() {
            "http_method" => self.method = Some(format!("{value:?}")),
            "request_target" => self.target = Some(format!("{value:?}")),
            _ => {}
        }
    }
}

impl RequestLine {
    fn render(self) -> Option<String> {
        Some(format!(
            "{} {} {} {}ms",
            self.method?, self.target?, self.status?, self.duration_ms?
        ))
    }
}

/// `07:16:02 INFO  GET /api/me 200 3ms id=cc0c4bfd`: time, level, message,
/// then the fields, then the first characters of the request ID when the
/// event happens inside a request. The request completion event is drawn as
/// `METHOD target status duration`.
pub(crate) struct Compact {
    clock: Clock,
}

impl Compact {
    pub(crate) fn new(clock: Clock) -> Self {
        Self { clock }
    }
}

impl<S, N> FormatEvent<S, N> for Compact
where
    S: Subscriber + for<'span> LookupSpan<'span>,
    N: for<'writer> FormatFields<'writer> + 'static,
{
    fn format_event(
        &self,
        context: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let metadata = event.metadata();
        let ansi = writer.has_ansi_escapes();

        paint(&mut writer, ansi, "2", |writer| {
            self.clock.format_time(writer)
        })?;
        writer.write_char(' ')?;
        paint(&mut writer, ansi, level_color(metadata.level()), |writer| {
            write!(writer, "{:<5}", metadata.level().as_str())
        })?;
        writer.write_char(' ')?;

        let request = (metadata.target() == REQUEST_EVENTS)
            .then(|| {
                let mut line = RequestLine::default();
                event.record(&mut line);
                line.render()
            })
            .flatten();
        match request {
            Some(line) => writer.write_str(&line)?,
            None => {
                if metadata.target() != REQUEST_EVENTS {
                    paint(&mut writer, ansi, "2", |writer| {
                        write!(writer, "{}:", metadata.target())
                    })?;
                    writer.write_char(' ')?;
                }
                context.format_fields(writer.by_ref(), event)?;
            }
        }

        if let Some(id) = request_id(context) {
            write!(writer, " id={id}")?;
        }
        writeln!(writer)
    }
}

fn request_id<S, N>(context: &FmtContext<'_, S, N>) -> Option<String>
where
    S: Subscriber + for<'span> LookupSpan<'span>,
    N: for<'writer> FormatFields<'writer> + 'static,
{
    for span in context.event_scope()? {
        let extensions = span.extensions();
        if let Some(id) = extensions.get::<RequestId>() {
            return Some(id.0.chars().take(SHORT_ID_CHARS).collect());
        }
    }
    None
}

fn level_color(level: &Level) -> &'static str {
    match *level {
        Level::ERROR => "31",
        Level::WARN => "33",
        Level::INFO => "32",
        Level::DEBUG => "34",
        Level::TRACE => "35",
    }
}

fn paint(
    writer: &mut Writer<'_>,
    ansi: bool,
    code: &str,
    body: impl FnOnce(&mut Writer<'_>) -> fmt::Result,
) -> fmt::Result {
    if ansi {
        write!(writer, "\x1b[{code}m")?;
        body(writer)?;
        writer.write_str("\x1b[0m")
    } else {
        body(writer)
    }
}
