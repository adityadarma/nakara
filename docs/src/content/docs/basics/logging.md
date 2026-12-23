---
title: Logging
description: Configure log levels, formats, and colors, and read the one-line request log.
---

Nakara logs through [`tracing`](https://docs.rs/tracing). The `nakara-logging` package installs the subscriber that prints those events. It is optional: an application without it compiles and runs, and framework events are simply not printed.

## Installing

Choose logging when you create the project, or add it later:

```bash
nakara new blog --profile http --with logging
# or, in an existing project
nakara add logging
```

`nakara add logging` enables the `logging` feature, writes `src/config/logging.rs`, registers it in `src/config/mod.rs`, and appends these lines to `.env.example`:

```dotenv
LOG_LEVEL=info
LOG_FORMAT=compact
LOG_COLOR=auto
```

`nakara remove logging` undoes all three.

## Configuration

The generated config reads three variables:

```rust
use nakara::core::env::{self, EnvError};
use nakara::logging::{LogColor, LogFormat, LoggingConfig};

pub fn logging() -> Result<LoggingConfig, EnvError> {
    Ok(LoggingConfig {
        filter: env::string("LOG_LEVEL").default("info")?,
        format: env::parse("LOG_FORMAT").default(LogFormat::Compact)?,
        color: env::parse("LOG_COLOR").default(LogColor::Auto)?,
    })
}
```

| Variable | Values | Default |
| --- | --- | --- |
| `LOG_LEVEL` | A level (`error`, `warn`, `info`, `debug`, `trace`), optionally followed by per-target directives | `info` |
| `LOG_FORMAT` | `compact`, `pretty`, `json` | `compact` |
| `LOG_COLOR` | `auto`, `always`, `never` | `auto` |

The config is validated while the application boots, so an invalid `LOG_LEVEL` or `LOG_FORMAT` stops the process before any command runs. The subscriber is installed when the console kernel starts a command, such as `serve` or `queue:work`.

### Levels and per-target directives

`LOG_LEVEL` uses the `tracing-subscriber` `EnvFilter` syntax. The first item is the default level, and each `target=level` pair after it overrides one crate or module:

```dotenv
# Everything at info, but only warnings from the database crate
LOG_LEVEL=info,nakara_database=warn

# Quiet in production: only warnings and errors
LOG_LEVEL=warn

# Show health-check requests too (they are logged at debug)
LOG_LEVEL=info,nakara_http::request=debug
```

:::caution
Write `warn`, not `warning`. `EnvFilter` reads `warning` as the name of a target, so `LOG_LEVEL=warning` does not set the warning level.
:::

### Formats

- `compact`: one short line per event for reading in a terminal. The time is shown as `HH:MM:SS`.
- `pretty`: multi-line events with source location, for local debugging.
- `json`: one JSON object per line, for log collectors. JSON output is never colored.

`pretty` and `json` print full RFC 3339 timestamps with the offset.

All timestamps use the application timezone from `APP_TIMEZONE` (see [Configuration](/getting-started/configuration/)), which defaults to `UTC`.

### Colors

- `auto`: color only when standard output is a terminal and `NO_COLOR` is not set.
- `always`: always emit ANSI colors.
- `never`: plain text.

## The request log

Every HTTP request produces exactly one completion event. With the `compact` format it looks like this:

```text
07:16:02 INFO  GET /api/me 200 3ms id=cc0c4bfd
```

The line shows the time, level, method, request target, status, duration, and the first eight characters of the request ID.

The level follows the status:

| Status | Level |
| --- | --- |
| 5xx | `error` |
| 4xx | `warn` |
| `/health` and `/up` with any other status | `debug` |
| Everything else | `info` |

Health probes are logged at `debug` so they do not flood the log. They still show up as `warn` or `error` when they fail.

Headers and bodies are never logged. Before the request target is recorded, credentials in the query string and token-shaped path segments are redacted. With `LOG_LEVEL=warn`, successful requests are not logged at all.

### Request IDs

Each request runs with a correlation ID:

- If the request carries an `x-request-id` header with 1 to 128 ASCII letters, digits, `.`, `_`, or `-`, that value is used.
- Otherwise a new UUID v4 is created.

The ID is returned in the `x-request-id` response header. It is the `correlation_id` field of the `http.request` span, so every event logged while handling the request carries it, including database and internal errors. In `compact` output this is the `id=` suffix, and in `json` output it is the span field.

Read the current ID in your own code with `CorrelationId::current()`:

```rust
use nakara::core::CorrelationId;

if let Some(id) = CorrelationId::current() {
    tracing::info!(correlation_id = %id.as_str(), "order placed");
}
```

## Logging from your application

Use the `tracing` macros directly. Events from your crate use its module path as the target, so you can tune them with `LOG_LEVEL`:

```rust
tracing::info!(order_id = order.id, "order placed");
tracing::warn!(attempts, "payment provider is slow");
```

```dotenv
LOG_LEVEL=info,blog::modules::orders=debug
```

### Keep secrets out of logs

The framework only logs values that pass through the redaction functions in `nakara::core::telemetry`, or values known to be safe, such as counts. Apply the same rule in application code:

| Function | Use |
| --- | --- |
| `redact_url(value)` | Hides URL userinfo, fragments, credential query parameters, and token-shaped path segments |
| `redact_header(name, value)` | Hides authorization, cookie, CSRF, API key, and token-like headers |
| `redact_field(name, value)` | Hides values under secret-shaped field names |
| `redact_text(value)` | Redacts free text and JSON, and limits its length |
| `redact_json(&value)` | Redacts secret-shaped fields in a JSON value, recursively |

```rust
use nakara::core::telemetry::redact_url;

tracing::warn!(url = %redact_url(&callback_url), "webhook failed");
```
