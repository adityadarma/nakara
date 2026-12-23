# nakara-cache

Cache stores for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::cache`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add cache
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["cache"] }
```

## What it provides

- `array`, `file`, `database`, and Redis stores, and custom stores.
- Named stores with a prefix, and the `cache:clear` and `make:cache-table` commands.

## Documentation

- [Cache](https://adityadarma.github.io/nakara/digging-deeper/cache/)
- [Redis](https://adityadarma.github.io/nakara/digging-deeper/redis/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
