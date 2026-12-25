# nakara-events

Application events with async listeners for the Nakara framework, plus the `make:event` and `make:listener` generators.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::events`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add events
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["events"] }
```

## What it provides

- `Emitter`, which holds listeners keyed by the event struct and runs them on `emit`.
- `EventProvider`, which binds one `Emitter` in the container and registers listeners at startup.
- `make:event` and `make:listener`, which write `src/events/` and `src/listeners/` files.

## Documentation

- [Events](https://adityadarma.github.io/nakara/digging-deeper/events/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
