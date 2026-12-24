# nakara-authorization

Gates, policies, and token ability checks for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::authorization`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add authorization
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["authorization", "authorization-authentication"] }
```

## What it provides

- `Gate`: abilities you define, `before` hooks, and `allows`, `denies`, and `authorize` checks for authenticated users.
- `Policy`: the rules for one resource type, answered by action.
- With the `authorization-authentication` feature, the `Authz` extractor, the `can` route middleware, and the `abilities` and `ability` middleware, which read what the authenticated token may do.

## Documentation

- [Authorization](https://adityadarma.github.io/nakara/security/authorization/)
- [Authentication](https://adityadarma.github.io/nakara/security/authentication/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
