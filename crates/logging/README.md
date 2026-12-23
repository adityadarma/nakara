# nakara-logging

Logging setup on top of `tracing` for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::logging`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add logging
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["logging"] }
```

## What it provides

- `LOG_LEVEL` with per-target directives, `LOG_FORMAT` (`compact`, `pretty`, `json`), and `LOG_COLOR`.
- Timestamps in `APP_TIMEZONE`, and one line per HTTP request with its correlation ID.
- Secret redaction helpers in `nakara::core::telemetry`.

## Documentation

- [Logging](https://adityadarma.github.io/nakara/basics/logging/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
