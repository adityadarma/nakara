---
title: Testing
description: Test a Nakara application through its HTTP kernel or console kernel, and run the framework's own test suite.
---

A generated application is a library named `app` (`src/lib.rs`) with a thin `src/main.rs`. Tests in the `tests/` folder can therefore import every module of the application, build it the same way `main` does, and drive it without opening a port.

## Where tests go

Keep test code out of `src/`. Put it in a `tests/` folder next to `src/`:

```text
tests/
  feature/
    main.rs        the whole application through its router or console kernel
  unit/
    main.rs        one piece at a time: a config loader, a model, a service
  support/
    mod.rs         shared helpers
```

Cargo builds each folder with a `main.rs` as one test binary. Load shared helpers with `#[path = "../support/mod.rs"] mod support;`.

```bash
cargo test                   # every test
cargo test --test feature    # only feature tests
cargo test --test unit       # only unit tests
```

`tokio` with the `full` feature is already a dependency of a generated project, so `#[tokio::test]` works without changes to `Cargo.toml`.

## Testing HTTP

`HttpKernel::into_application()` starts every provider and returns an `HttpApplication` without binding a port. `handle` sends one buffered request through the full pipeline: request ID, global middleware, groups, route middleware, and the handler.

```rust
// tests/feature/main.rs
use nakara::core::Application;
use nakara::http::{StatusCode, contract::{Body, HttpRequest, Request}};

fn get(uri: &str) -> HttpRequest {
    let (parts, ()) = nakara::http::http::Request::builder()
        .uri(uri)
        .body(())
        .unwrap()
        .into_parts();
    Request::new(parts, Body::new())
}

#[tokio::test]
async fn lists_posts() {
    let app = app::config::register(Application::builder())
        .build()
        .await
        .unwrap();
    let application = app::kernel::http(app).into_application().await.unwrap();

    let response = application.handle(get("/posts")).await;

    assert_eq!(response.parts.status, StatusCode::OK);
    assert_eq!(&response.body[..], b"[]");
    application.shutdown();
}
```

For a request with a body, set the method and headers on the builder and pass the bytes as the body:

```rust
use nakara::http::contract::{Method, header};

let (parts, ()) = nakara::http::http::Request::builder()
    .method(Method::POST)
    .uri("/posts")
    .header(header::CONTENT_TYPE, "application/json")
    .body(())
    .unwrap()
    .into_parts();
let request = Request::new(parts, Body::from(r#"{"title":"Hello"}"#));
```

Call `shutdown()` when the test ends so providers close their connections in reverse order. Dropping the `HttpApplication` also shuts it down once, as a fallback.

`HttpApplication::container()` gives access to the container, so a test can resolve a service and check its state after a request.

### Testing a single controller

To test one controller without the application's providers, build an `Application` with no configs:

```rust
use nakara::prelude::*;

#[tokio::test]
async fn ping_answers() {
    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .route(app::modules::health::controller::HealthController)
        .into_application()
        .await
        .unwrap();
    // ...
}
```

Add `.provider(..)` or `.bind(..)` for the services the controller injects.

## Testing console commands

The console kernel runs a command from a list of arguments, the same way `main` passes `std::env::args()`:

```rust
#[tokio::test]
async fn list_shows_commands() {
    let app = app::config::register(nakara::core::Application::builder())
        .build()
        .await
        .unwrap();
    app::kernel::console(app).run(["list"]).await.unwrap();
}
```

A worker or scheduler application is tested the same way: run a single command such as `schedule:run`, or call your job handlers and scheduled tasks directly.

## Configuration in tests

Tests use the same config loaders as the application. `Application::builder().build()` loads `.env` with `dotenvy`, and variables already set in the process environment win. Set the variables a test needs in the environment of `cargo test`, or in CI:

```bash
DB_CONNECTION=sqlite DB_DATABASE=test.db cargo test
```

Config errors name the variable and never the value, so a failing test does not print secrets.

## Test-friendly drivers

Several services have an in-process driver that keeps tests free of external services:

| Service | Driver | Notes |
| --- | --- | --- |
| Session | `array` | Sessions live in memory |
| Cache | `array` | Values live in memory |
| Queue | `sync` | Jobs run in the same process |
| Schedule | `array` | Leases and claims live in memory |
| Mail | `array` | Messages are kept in memory instead of sent; `fail` makes every send fail |
| Storage | `local` | Point the disk root at a temporary directory |

Views can register templates from strings with `ViewManagerBuilder::template`. See [Views](/basics/views/).

## Developing the framework

From the repository root:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features
cargo test --workspace --all-features
```

Each crate can also be tested alone, which catches missing feature declarations:

```bash
cargo test -p nakara-session --all-features
```

Framework tests live in separate files under `crates/<crate>/tests/unit/`, loaded from the source file they test with `#[cfg(test)] #[path = "../tests/unit/<file>.rs"] mod tests;`. This keeps access to private items without inline test modules.

### External services

Tests that need a real server read its URL from the environment and are skipped without it:

| Variable | Service |
| --- | --- |
| `NAKARA_TEST_REDIS_URL` | Redis, for example `redis://127.0.0.1:6379` |
| `NAKARA_TEST_POSTGRES_URL` | PostgreSQL, for example `postgres://postgres:postgres@127.0.0.1:5432/postgres` |
| `NAKARA_TEST_MYSQL_URL` | MySQL, for example `mysql://root:root@127.0.0.1:3306/mysql` |

To run the Redis tests locally:

```bash
docker run -d --rm --name nakara-redis -p 127.0.0.1:6379:6379 redis:7-alpine
NAKARA_TEST_REDIS_URL=redis://127.0.0.1:6379 cargo test --workspace --all-features
```

The `nakara-cli` tests create real projects and resolve dependencies, so they are slow and need network access to `index.crates.io`.

### CI

`.github/workflows/ci.yml` runs three kinds of jobs:

- **framework:** format, clippy, and the whole workspace with every feature, against Redis, PostgreSQL, and MySQL services.
- **crate-\*:** one job per crate, `cargo test -p <crate> --all-features`.
- **feature-\*:** an explicit feature matrix, so code behind `cfg(not(feature = ...))` is built too. Examples: `cargo check -p nakara --no-default-features` (core only), `--features http-actix`, `--features validation-database` without an ORM, and `cargo test -p nakara-queue --no-default-features`.
