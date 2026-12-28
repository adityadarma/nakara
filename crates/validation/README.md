# nakara-validation

Request validation for the Nakara framework, built on the `validator` crate.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::validation`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add validation
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["validation", "validation-http"] }
```

## What it provides

- `#[derive(Validate)]` with the rules of `validator`, plus `required_if`, `required_with`, and `sometimes`.
- `ValidJson<T>` and `ValidForm<T>` with `validation-http`, and `ValidMultipart<T>` with file rules (`file`, `files`) with `validation-multipart`. `ValidForm<T>` redirects back with the errors flashed when `validation-session` is on.
- `unique` and `exists` rules against the database with `validation-database`.
- A 422 response with the messages of every failing field.
- `make:validation <name>`, which writes `src/validations/<name>.rs`. `ValidationProvider` registers it.

## Documentation

- [Validation](https://adityadarma.github.io/nakara/basics/validation/)
- [Requests and Responses](https://adityadarma.github.io/nakara/basics/requests-responses/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
