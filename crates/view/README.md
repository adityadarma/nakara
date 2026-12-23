# nakara-view

Template views for the Nakara framework, rendered with MiniJinja.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::view`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add view
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["view", "view-http"] }
```

## What it provides

- `ViewManager` and the `View` facade, with templates named by dotted paths such as `emails.welcome`.
- `VIEW_PATH` and `VIEW_EXTENSION` settings.
- The `Html` response type for handlers with the `view-http` feature.

## Documentation

- [Views](https://adityadarma.github.io/nakara/basics/views/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
