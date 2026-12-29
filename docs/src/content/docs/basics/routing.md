---
title: Routing and Controllers
description: Declare routes with the #[controller] attribute, read path parameters, and attach middleware.
---

Routes are declared on controllers with the `#[controller]` attribute. It is the only way an application declares routes: the router methods it expands to are internal.

## A controller

```rust
use nakara::prelude::*;
use nakara::http::{Path, StatusCode};

pub struct TodosController;

#[controller("/todos")]
impl TodosController {
    #[get("/")]
    async fn index() -> HttpResult<Json<Vec<String>>> {
        Ok(Json(vec!["write docs".into()]))
    }

    #[get("/{id}")]
    async fn show(Path(id): Path<i64>) -> HttpResult<String> {
        Ok(format!("todo {id}"))
    }

    #[post("/")]
    async fn store() -> StatusCode {
        StatusCode::CREATED
    }
}
```

- `#[controller("/prefix")]` sets the path prefix of every route in the `impl`. Without an argument the prefix is `/`.
- `#[get]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]`, and `#[head]` turn an associated function into a route handler. One function may carry several of them, for example `#[get("/{id}")]` and `#[head("/{id}")]`.
- Functions without a route attribute stay ordinary functions.
- Place every other attribute below `#[controller]`, because `#[controller]` reads and removes them.

Handlers are `async fn`s. Their arguments are extractors and their return type implements `IntoResponse`. See [Requests and Responses](/basics/requests-responses/).

## Registering a controller

Add the controller to `routes()` in `src/controllers/mod.rs`, or in `src/modules/mod.rs` when it lives in a module:

```rust
pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        Box::new(todos::TodosController),
        // nakara:routes:end
    ]
}
```

The first `make:controller` adds `.routes(crate::controllers::routes())` to `src/kernel.rs`, and the first `make:module` adds `.routes(crate::modules::routes())`. A project that uses only one of them has only that line. You can also add one controller with `HttpKernel::route(TodosController)`.

## Generating a controller

```bash
cargo run -- make:controller posts                           # src/controllers/posts.rs
cargo run -- make:controller --module blog --single          # src/modules/blog/controller.rs
cargo run -- make:controller comments --module blog --folder # src/modules/blog/controllers/comments.rs
```

The generator writes a `<Name>Controller` struct and registers it above `// nakara:routes:end`. It creates the registry the first time. A controller with `--module` needs the module first, so run `make:module` before it. If the marker is missing, it fails. The generated file looks like this:

```rust
use nakara::prelude::*;

pub struct PostsController;

#[controller("/posts")]
impl PostsController {
    #[get("/")]
    async fn index() -> HttpResult<Json<nakara::core::json::Value>> {
        Ok(Json(nakara::core::json::json!([])))
    }
}
```

Flags: `--module <name>` with `--single` or `--folder`, `--force` to overwrite, and `--dry-run` to only print the changes. See [Modules](/basics/modules/).

## Path parameters

Write a parameter as `{name}` in the path.

`Path<T>` reads the single parameter of a route and parses it with `FromStr`. An unparseable value is a 400 response:

```rust
#[get("/{id}")]
async fn show(Path(id): Path<i64>) -> HttpResult<String> {
    Ok(format!("todo {id}"))
}
```

For routes with more than one parameter, use `RouteParams`. It keeps the parameters in declaration order:

```rust
use nakara::http::{HttpError, RouteParams};

#[get("/{post}/comments/{comment}")]
async fn comment(params: RouteParams) -> HttpResult<String> {
    let post = params.get("post").ok_or_else(|| HttpError::BadRequest("missing post".into()))?;
    let comment = params.get("comment").unwrap_or_default();
    Ok(format!("{post}/{comment}"))
}
```

`Path<T>` on a route with several parameters is a programming error and returns a 500.

## Unmatched routes

| Situation | Response |
| --- | --- |
| No route matches the path | 404 `{"error":{"message":"route not found"}}` |
| The path matches, but not the method | 405 with an `Allow` header listing the methods |
| `HEAD` on a path that only has `GET` | The `GET` handler runs and the body is dropped |

## Middleware on controllers and routes

Three attributes attach middleware. On the `impl` they apply to every route; on a function they apply to that route only.

```rust
use nakara::authentication::auth;
use nakara::authorization::abilities;
use nakara::http::{StatusCode, throttle};

#[controller("/orders")]
#[middleware_group("api")]
impl OrdersController {
    #[get("/")]
    #[middleware(abilities::<User>(["orders:read"]))]
    async fn index() -> HttpResult<Json<Vec<Order>>> { /* ... */ }

    #[post("/")]
    #[middleware(throttle(10, 1))]
    async fn store() -> HttpResult<StatusCode> { /* ... */ }

    #[get("/public")]
    #[skip_middleware("auth")]
    async fn public() -> &'static str { "open" }
}
```

| Attribute | Effect |
| --- | --- |
| `#[middleware(expr)]` | Adds one middleware. `expr` is any expression of type `HttpMiddleware` |
| `#[middleware_group("name")]` | Adds every middleware of a group defined in `src/kernel.rs` |
| `#[skip_middleware("name")]` | Leaves out every middleware with that name, including ones that came from a group |

Order rules:

- Middleware runs in the order written.
- The `impl`'s middleware runs before (outside) a function's middleware.
- Global middleware from `HttpKernel::middleware` runs before every group and route middleware.

Startup fails when a route joins an unknown group or skips a name it does not use. Global middleware cannot be skipped. Only named middleware can be skipped: `auth`, `guest`, `can`, `abilities`, `ability`, and `throttle` are named after themselves, and your own middleware gets a name with `HttpMiddleware::named("name")`.

See [Middleware](/basics/middleware/) for writing middleware and defining groups.
