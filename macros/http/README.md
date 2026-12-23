# nakara-http-macros

Attribute macros for Nakara HTTP controllers.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust.

This crate is an implementation detail of [`nakara-http`](https://crates.io/crates/nakara-http), which re-exports its macros. Depend on the `nakara` facade (`nakara::http`) instead of on this crate.

## What it provides

- `#[controller("/prefix")]`, which turns an inherent `impl` into a set of routes.
- The route attributes `#[get]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]`, and `#[head]`, and the per-route `#[middleware]`, `#[middleware_group]`, and `#[skip_middleware]`.

## Documentation

- [Routing and Controllers](https://adityadarma.github.io/nakara/basics/routing/)
- [Middleware](https://adityadarma.github.io/nakara/basics/middleware/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
