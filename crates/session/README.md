# nakara-session

HTTP sessions and CSRF protection for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::session`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add session
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["session"] }
```

## What it provides

- `database`, `redis`, `file`, `array`, and encrypted `cookie` drivers, and custom drivers.
- The `start_http` and `verify_csrf_http` middleware, with the `_token` form field and CSRF header.
- Cookie settings, a lifetime, and the `session:prune` and `make:session-table` commands.

## Documentation

- [Sessions and CSRF](https://adityadarma.github.io/nakara/security/sessions/)
- [Authentication](https://adityadarma.github.io/nakara/security/authentication/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
