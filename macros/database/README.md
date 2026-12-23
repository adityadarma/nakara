# nakara-database-macros

Derive macros for Nakara database models.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust.

This crate is an implementation detail of [`nakara-database`](https://crates.io/crates/nakara-database), which re-exports its macros. Depend on the `nakara` facade (`nakara::database`) instead of on this crate.

## What it provides

- `#[derive(Model)]` with the `model`, `column`, `belongs_to`, `has_one`, `has_many`, `many_to_many`, and `many_through` attributes.
- `#[derive(FromQueryResult)]` and the `create!` macro.

## Documentation

- [Models](https://adityadarma.github.io/nakara/database/models/)
- [Relationships](https://adityadarma.github.io/nakara/database/relationships/)
- [Query Builder](https://adityadarma.github.io/nakara/database/query-builder/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
