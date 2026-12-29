---
title: Modules
description: Group the controllers, services, and models of one feature in a folder under src/modules.
---

A module is the folder of one feature, such as `blog` or `billing`. It lives in `src/modules/<name>/` and holds that feature's controllers, services, and models. Modules are plain Rust modules: nothing is discovered at build time, and every file is declared with a `mod` line.

## Creating a module

```bash
cargo run -- make:module blog
```

This writes `src/modules/blog/mod.rs` and adds `pub mod blog;` to `src/modules/mod.rs`. The first module also creates `src/modules/mod.rs`, declares it in `src/lib.rs`, and adds `.routes(crate::modules::routes())` to `src/kernel.rs`. Add `--dry-run` to see what would change without writing anything.

`make:module` comes with the HTTP generators, so it is available in applications that call `.serve(..)` in `src/kernel.rs`.

## Adding parts to a module

Each generator takes `--module <name>` plus a layout flag:

| Flag | Writes | Use it when |
| --- | --- | --- |
| `--single` | `src/modules/<module>/<kind>.rs` | The module has one part of this kind |
| `--folder` | `src/modules/<module>/<kinds>/<name>.rs`, listed in `<kinds>/mod.rs` | The module has several parts of this kind |

```bash
cargo run -- make:controller --module blog --single              # modules/blog/controller.rs
cargo run -- make:controller comments --module blog --folder     # modules/blog/controllers/comments.rs
cargo run -- make:service --module blog --single                 # modules/blog/service.rs
cargo run -- make:service PostPublisher --module blog --folder   # modules/blog/services/post_publisher.rs
cargo run -- make:model post_comment --module blog               # modules/blog/models/post_comment.rs
```

Rules:

- Inside a module, `--single` or `--folder` is required. `make:model` and `make:listener` are the exceptions: `make:model` always writes `models/<name>.rs`, and `make:listener` always writes `<module>/listeners/<name>.rs`, one file per listener, and refuses `--single`.
- `--single` uses the module name when you leave out the name. `--folder` needs a name.
- `--single` on a file that already exists adds the new item below the existing ones, merging its `use` lines. It fails only when the file already defines the same name; `--force` then replaces the whole file.
- The module must exist first; otherwise the generator asks you to run `make:module`.
- `--single` and `--folder` only apply with `--module`.
- `--force` overwrites an existing file. `--dry-run` writes nothing.

Without `--module`, a generator writes to the top level: `src/<kinds>/<name>.rs`, for example `src/services/mailer.rs`. The name is required there.

Middleware and providers are shared by the whole application, so they never go in a module. `make:middleware` always writes `src/middleware/<name>.rs` and `make:provider` always writes `src/providers/<name>.rs`.

## A module layout

A module with a few parts looks like this:

```text
src/modules/
  mod.rs              pub mod blog; and routes()
  blog/
    mod.rs            mod controllers; mod service; mod models;
    controllers/
      mod.rs
      posts.rs
      comments.rs
    service.rs
    models/
      mod.rs
      post.rs
```

## Registering controllers

`src/modules/mod.rs` lists the controllers that live inside modules in `routes()`. `make:controller --module blog` adds the line above the marker for you. Controllers outside a module go to `src/controllers/mod.rs` instead, see [Routing](/basics/routing/):

```rust
use nakara::prelude::*;

pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        Box::new(blog::controllers::posts::PostsController),
        Box::new(blog::controllers::comments::CommentsController),
        // nakara:routes:end
    ]
}
```

`src/kernel.rs` passes this list to `HttpKernel::routes(crate::modules::routes())`. Routes are built after every provider has booted. See [Routing](/basics/routing/).

## Modules in console, worker, and scheduler processes

Profiles without HTTP (worker, scheduler, console) generate a `modules::all()` function instead. It returns providers that the console kernel starts after the framework providers:

```rust
use nakara::core::Provider;

pub fn all() -> Vec<Box<dyn Provider>> {
    vec![
        Box::new(crate::modules::reports::ReportsProvider),
    ]
}
```

```rust
ConsoleKernel::new(app)
    .providers(providers::all())
    .modules(modules::all())
```

A module provider can bind the module's services and return its console commands from `Provider::commands()`. See [Application and Providers](/basics/application/) and [Console Commands](/basics/console/).
