# nakara-http

HTTP contract, kernel, routing, and middleware for the Nakara framework. Axum is the default server adapter and Actix Web is optional.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::http`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add http
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["http", "http-axum"] }
```

## What it provides

- `HttpKernel`: global middleware, middleware groups, and the routes of the application.
- Routes declared with the `#[controller]` attribute (`#[get]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]`, `#[head]`).
- Extractors (`Json`, `Form`, `Path`, `RouteParams`, `Extension`, `State`, `Inject`) and `HttpError`, which renders as JSON.
- The `throttle` rate limiter, request IDs in the `x-request-id` header, and one completion event per request.
- The `serve` command and the `make:module`, `make:controller`, and `make:middleware` generators. `make:controller` registers in `src/controllers/mod.rs`, or in `src/modules/mod.rs` with `--module`. Each registry and its line in `src/kernel.rs` are created on first use.
- `http-axum` or `http-actix` selects the server; the kernel has none of its own.

## Documentation

- [Routing and Controllers](https://adityadarma.github.io/nakara/basics/routing/)
- [Middleware](https://adityadarma.github.io/nakara/basics/middleware/)
- [Requests and Responses](https://adityadarma.github.io/nakara/basics/requests-responses/)
- [Your First Project](https://adityadarma.github.io/nakara/getting-started/first-project/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
