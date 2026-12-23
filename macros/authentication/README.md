# nakara-authentication-macros

Derive macros for Nakara authentication.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust.

This crate is an implementation detail of [`nakara-authentication`](https://crates.io/crates/nakara-authentication), which re-exports its macros. Depend on the `nakara` facade (`nakara::authentication`) instead of on this crate.

## What it provides

- `#[derive(Authenticatable)]` for a struct with named fields, with the `auth` attribute for the identifier and password fields.

## Documentation

- [Authentication](https://adityadarma.github.io/nakara/security/authentication/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
