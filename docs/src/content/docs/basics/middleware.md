---
title: Middleware
description: Write HTTP middleware, apply it globally, in groups, or per route, and use the built-in middleware.
---

Middleware runs around a handler. It can inspect or change the request, stop it with its own response, or change the response on the way out. Middleware is server-neutral, so the same code runs on Axum and Actix Web.

## Writing middleware

```bash
cargo run -- make:middleware security_headers
```

This writes `src/middleware/security_headers.rs` and declares it in `src/middleware/mod.rs` and `src/lib.rs`. Middleware is shared by every module, so `make:middleware` has no `--module`, `--single`, or `--folder`. It accepts `--force` and `--dry-run`.

The generated file:

```rust
use nakara::http::{Next, Response, contract::HttpRequest};
use nakara::prelude::*;

pub fn middleware() -> HttpMiddleware {
    HttpMiddleware::new(handle)
}

async fn handle(request: HttpRequest, next: Next) -> Response {
    // Runs before the handler. Return a response here to stop the request.
    let response = next.run(request).await;
    // Runs after the handler.
    response
}
```

A complete example that adds a header to every response:

```rust
use nakara::http::{IntoResponse, Next, Response, contract::{HeaderValue, HttpRequest}};
use nakara::prelude::*;

pub fn middleware() -> HttpMiddleware {
    HttpMiddleware::new(handle).named("security_headers")
}

async fn handle(request: HttpRequest, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    response
}
```

### Constructors

| Constructor | Function signature | Use it when |
| --- | --- | --- |
| `HttpMiddleware::new(f)` | `async fn(HttpRequest, Next) -> Response` | The middleware needs nothing else |
| `HttpMiddleware::container(f)` | `async fn(Container, HttpRequest, Next) -> Response` | It reads services from the application container |
| `HttpMiddleware::state(s, f)` | `async fn(S, HttpRequest, Next) -> Response` | It carries its own settings, cloned for each request |

`next.container()` also returns the container inside any middleware.

`.named("name")` gives the middleware a name, so a route can leave it out with `#[skip_middleware("name")]`. Middleware without a name cannot be skipped.

## Where middleware runs

| Level | Declared in | Applies to |
| --- | --- | --- |
| Global | `HttpKernel::middleware(..)` in `src/kernel.rs` | Every request, including unmatched routes. Cannot be skipped |
| Group | `HttpKernel::middleware_group(..)`, joined with `#[middleware_group("name")]` | Every route that joins the group |
| Controller | `#[middleware(..)]` on the `impl` | Every route of the controller |
| Route | `#[middleware(..)]` on a function | That route only |

Global middleware runs first. Then the controller's middleware runs, then the route's, in the order written. For global middleware, the last item registered is the outermost.

```rust
pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        .routes(crate::controllers::routes())
        .routes(crate::modules::routes())
        .middleware(crate::middleware::security_headers::middleware())
}
```

## Middleware groups

A group is a named list of middleware, such as `web` for browser routes and `api` for token routes. Define groups in `src/kernel.rs`:

```rust
use nakara::authentication::auth;
use nakara::http::Throttle;

pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        .routes(crate::controllers::routes())
        .routes(crate::modules::routes())
        .middleware_group("web", [
            HttpMiddleware::container(nakara::session::start_http),
            HttpMiddleware::new(nakara::session::verify_csrf_http),
        ])
        .middleware_group("api", [auth::<User>(["api"])])
        .append_to_group("api", Throttle::new(60, 1).name("api").middleware())
}
```

| Method | Effect |
| --- | --- |
| `middleware_group(name, [..])` | Defines the group, replacing any earlier definition |
| `append_to_group(name, m)` | Adds `m` at the end, creating the group if needed |
| `prepend_to_group(name, m)` | Adds `m` at the start, creating the group if needed |

Group names are resolved when the router is built, so a group can be defined or extended after the controllers that use it. A route that joins an unknown group fails startup.

Join a group on a controller or a single route:

```rust
#[controller("/dashboard")]
#[middleware_group("web")]
impl DashboardController {
    #[get("/")]
    async fn index() -> &'static str { "dashboard" }
}
```

## Skipping middleware

`#[skip_middleware("name")]` removes every middleware with that name from a route, or from every route of a controller when it is on the `impl`. It also removes middleware that comes from a group:

```rust
#[controller("/account")]
#[middleware_group("api")]
impl AccountController {
    #[get("/me")]
    async fn me() -> &'static str { "me" }

    #[post("/token")]
    #[skip_middleware("auth")]
    async fn issue_token() -> &'static str { "token" }
}
```

Skipping a name the route does not use fails startup, so a typo cannot silently leave a route unprotected.

## Built-in middleware

| Middleware | Crate | Name | Effect |
| --- | --- | --- | --- |
| `auth::<User>([guards])` | `nakara-authentication` | `auth` | Requires a user from the first guard that accepts the request; otherwise 401 with the last guard's `WWW-Authenticate` challenge |
| `guest::<User>([guards])` | `nakara-authentication` | `guest` | Answers 403 when any guard already authenticates the request, for login and registration routes |
| `can::<User>("ability")` | `nakara-authorization` | `can` | Requires the `Gate` to allow an ability without a resource. Runs after `auth` |
| `abilities::<User>([..])` | `nakara-authorization` | `abilities` | Requires every listed token ability. Runs after `auth` |
| `ability::<User>([..])` | `nakara-authorization` | `ability` | Requires at least one listed ability. Runs after `auth` |
| `throttle(max, minutes)` | `nakara-http` | `throttle` | Rate limit per client |
| `session::start_http` | `nakara-session` | none | Loads the session and saves it after the handler |
| `session::verify_csrf_http` | `nakara-session` | none | Checks the CSRF token on unsafe methods. Must run inside `start_http` |

`abilities` and `ability` answer 401 without `auth` and 403 with `WWW-Authenticate: Bearer error="insufficient_scope"` when an ability is missing. Session and basic credentials hold every ability; tokens hold only the abilities they were issued with. See [Authentication](/security/authentication/), [Authorization](/security/authorization/), and [Sessions and CSRF](/security/sessions/).

### Rate limiting

```rust
use nakara::http::{StatusCode, Throttle, throttle};

// 5 requests per minute per client address
#[post("/login")]
#[middleware(throttle(5, 1))]
async fn login() -> &'static str { "ok" }

// A configured limit for a whole group
Throttle::per_seconds(100, 10)
    .name("api")
    .by(|request| {
        request
            .parts
            .headers
            .get("x-api-key")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    })
    .middleware()
```

| Builder | Meaning |
| --- | --- |
| `Throttle::new(max, minutes)` | `max` requests per `minutes`, like `throttle:60,1` in Laravel. Zero is raised to one |
| `Throttle::per_seconds(max, seconds)` | Same, with the window in seconds |
| `.name(..)` | Separates the counters of this limit from other limits in a shared store. Defaults to `<max>:<seconds>` |
| `.store(..)` | Where counters live. Defaults to a `MemoryThrottleStore` of its own |
| `.by(..)` | The key to count, such as a user ID or API key. `None` leaves the request unlimited. Never use a secret as the key |

Behavior:

- A request over the limit gets 429 with `Retry-After`.
- Every response carries `X-RateLimit-Limit` and `X-RateLimit-Remaining`. When limits stack, for example a group limit and a stricter limit on one route, the headers show the limit with the fewest requests left.
- One `Throttle` attached to several routes shares one counter, so a limit on a group limits the group as a whole.
- The default key is the client address set by the server adapter. A request without a key is not limited.
- If the store fails, the request goes through and the failure is logged.

## Request IDs

Every request runs inside built-in request handling, before any middleware. It reads or creates a correlation ID, returns it in the `x-request-id` response header, and logs one line when the request completes. See [Logging](/basics/logging/).
