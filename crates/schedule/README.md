# nakara-schedule

Modular cron scheduler, overlap leases, and one-server claims for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::schedule`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add schedule
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["schedule"] }
```

## What it provides

- Cron expressions evaluated in IANA time zones (`APP_TIMEZONE`).
- Overlap protection and one-server claims, with `array` and Redis stores.
- The `schedule:work`, `schedule:run`, and `schedule:list` commands.

## Documentation

- [Task Scheduling](https://adityadarma.github.io/nakara/digging-deeper/scheduling/)
- [Redis](https://adityadarma.github.io/nakara/digging-deeper/redis/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
