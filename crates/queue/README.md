# nakara-queue

Job queues with retries for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::queue`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add queue
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["queue"] }
```

## What it provides

- Jobs with retries, backoff, timeouts, and failed-job handling.
- `sync`, `database`, and Redis drivers, and custom backends.
- The `queue:work`, `queue:failed`, `queue:retry`, `queue:stats`, and `queue:health` commands, and the `make:job` generator.

## Documentation

- [Queues](https://adityadarma.github.io/nakara/digging-deeper/queues/)
- [Redis](https://adityadarma.github.io/nakara/digging-deeper/redis/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
