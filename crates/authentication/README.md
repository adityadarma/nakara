# nakara-authentication

Guard-based authentication (token, session, basic) for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::authentication`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add authentication
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["authentication"] }
```

## What it provides

- Named guards with `token`, `session`, and `basic` drivers, and custom drivers through `AuthManagerBuilder::extend`.
- The `auth` and `guest` route middleware and the `CurrentUser` extractor.
- `#[derive(Authenticatable)]` and user providers, including one backed by the database.
- Opaque, revocable access tokens. Nakara does not use JWT or refresh tokens.

## Documentation

- [Authentication](https://adityadarma.github.io/nakara/security/authentication/)
- [Sessions and CSRF](https://adityadarma.github.io/nakara/security/sessions/)
- [Hashing](https://adityadarma.github.io/nakara/security/hashing/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
