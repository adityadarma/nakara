# nakara-redis

Named Redis connections for the Nakara framework, shared by sessions, cache, queue, and the scheduler.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::redis`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add redis
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["redis"] }
```

## What it provides

- One `default` connection read from `REDIS_HOST`, `REDIS_PORT`, `REDIS_USERNAME`, `REDIS_PASSWORD`, and `REDIS_DB`, and more connections by name.
- A `redis::Client` bound in the container for each connection.

## Documentation

- [Redis](https://adityadarma.github.io/nakara/digging-deeper/redis/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
