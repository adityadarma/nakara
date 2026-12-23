# nakara-validation-macros

Derive macros for Nakara request validation.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust.

This crate is an implementation detail of [`nakara-validation`](https://crates.io/crates/nakara-validation), which re-exports its macros. Depend on the `nakara` facade (`nakara::validation`) instead of on this crate.

## What it provides

- `#[derive(Validate)]` with the `validate` attribute, including the multipart `file` and `files` rules and the `unique` and `exists` database rules.

## Documentation

- [Validation](https://adityadarma.github.io/nakara/basics/validation/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
