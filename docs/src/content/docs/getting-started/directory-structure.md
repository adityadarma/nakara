---
title: Directory Structure
description: The files nakara new generates, what each one does, and how the registry markers work.
---

A Nakara application is an ordinary Cargo package. The generated files are plain Rust that you own and edit. This page describes the layout of an HTTP project created with:

```bash
nakara new demo --profile http --with database --driver database=sqlite
```

## Overview

```text
demo/
  .env.example          environment variables the enabled features read
  .gitignore
  Cargo.toml            the `nakara` dependency and its feature list
  src/
    main.rs             entry point; only calls app::run()
    lib.rs              library root (`app`), module list, run()
    kernel.rs           joins providers and modules for each process kind
    config/
      mod.rs            the configs![...] registry
      app.rs            ApplicationConfig: APP_KEY, APP_TIMEZONE
      database.rs       DatabaseConfig
      server.rs         ServerConfig: HTTP_HOST, HTTP_PORT
    providers/
      mod.rs            framework and application providers, in order
    database/
      mod.rs            ApplicationDatabase: migrations and seeders
      migrations/mod.rs migrations![...] registry
      seeders/mod.rs    database_seeders![...] registry
```

Other features add their own files when you enable them. `make:controller` adds `src/controllers/` and `make:module` adds `src/modules/` the first time you use them. `queue` adds `src/jobs/mod.rs`, `schedule` adds `src/schedules/mod.rs`, and each package with a config adds `src/config/<name>.rs`. Generators add folders such as `src/middleware/` and `src/services/` the first time you use them.

## Cargo.toml

```toml
[package]
name = "demo"
version = "0.1.0"
edition = "2024"
publish = false

# `nakara remove` uses the profile to switch src/kernel.rs when the
# package providing it is removed.
[package.metadata.nakara]
profile = "http"

# Every application library is `app`, so `src/main.rs` is the same in all projects.
[lib]
name = "app"

[dependencies]
nakara = { version = "0.1.0", default-features = false, features = ["database", "database-http", "database-sqlite", "http", "http-axum"] }
tokio = { version = "1", features = ["full"] }
anyhow = "1"
# Job payloads and JSON responses use serde types.
serde = { version = "1", features = ["derive"] }
```

- `[package.metadata.nakara] profile` records the profile. `nakara remove` reads it to switch `src/kernel.rs` to the `console` profile when you remove the package that provides the current one.
- `[lib] name = "app"` gives every application the same library name, so `src/main.rs` is identical in all projects.
- The `features` array is the list `nakara add` and `nakara remove` edit.

## .env.example and .gitignore

`.env.example` lists the variables of the enabled features, with working local values. Copy it to `.env` for development. The CLI adds and removes lines as features change. See [Configuration](/getting-started/configuration/).

`.gitignore` keeps build output, local secrets, and local data out of git:

```text
/target
.env
*.db
*.db-shm
*.db-wal
*.db.migrate.lock
/storage
```

## src/main.rs and src/lib.rs

`main.rs` is only the entry point:

```rust
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    app::run().await
}
```

`lib.rs` declares the top-level modules and builds the application:

```rust
pub mod config;
pub mod database;
pub mod kernel;
pub mod modules;
pub mod providers;
// nakara:modules:end

pub async fn run() -> anyhow::Result<()> {
    let app = config::register(nakara::core::Application::builder())
        .build()
        .await?;
    kernel::console(app)
        .run(std::env::args().skip(1))
        .await
        .map_err(|error| anyhow::anyhow!(error))
}
```

`config::register` registers every config loader. `build()` loads `.env`. The console kernel then runs the command named on the command line, or the profile's default command when there is none. Keeping the code in a library lets integration tests build the same application. See [Testing](/reference/testing/).

## src/kernel.rs

The kernel decides which providers and modules a process starts. Its shape depends on the profile. For `http`:

```rust
use nakara::prelude::*;

use crate::providers;

pub fn console(app: Application) -> ConsoleKernel<dyn Provider> {
    ConsoleKernel::new(app)
        .providers(providers::all())
        .serve(http)
}

pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        // nakara:routes:end
}
```

`make:controller` and `make:module` add `.routes(crate::controllers::routes())` and `.routes(crate::modules::routes())` above the marker the first time you use each. `serve(http)` registers the `serve` command and makes it the default. The `worker` and `scheduler` profiles use `.modules(modules::all())` with `.default_command("queue:work")` or `.default_command("schedule:work")`. The `console` profile has no default command, so running the binary without arguments lists the commands. See [Application](/basics/application/) and [Console](/basics/console/).

## src/config/

One file per service. Each file holds one loader function that returns a config struct, and `mod.rs` lists them once:

```rust
nakara::core::configs![
    app::app,
    database::database,
    server::server,
    // nakara:configs:end
];
```

The macro declares `pub mod app;` and the others, and generates `config::register`. See [Configuration](/getting-started/configuration/).

## src/providers/

Providers bind framework services, such as the database pool, into the application container. `mod.rs` lists them in start order:

```rust
use nakara::core::Provider;
use nakara::database::DatabaseProvider;
// nakara:imports:end

#[rustfmt::skip]
pub fn all() -> Vec<Box<dyn Provider>> {
    vec![
        Box::new(DatabaseProvider::new().source(crate::database::ApplicationDatabase)),
        // nakara:providers:end
    ]
}
```

`nakara add` inserts the import above `// nakara:imports:end` and the entry above `// nakara:providers:end`. Each entry stays on one line, so `#[rustfmt::skip]` keeps rustfmt from reflowing them. When a provider needs another one, the CLI writes `.depends_on(&["redis"])` into its entry. `cargo run -- make:provider audit_trail` writes `src/providers/audit_trail.rs` and registers it here.

## src/controllers/

A new HTTP project has neither `src/controllers/` nor `src/modules/`. The first `make:controller posts` creates `src/controllers/mod.rs`, declares it in `src/lib.rs`, and adds `.routes(crate::controllers::routes())` to `src/kernel.rs`. It is the registry of the controllers that do not belong to a module:

```rust
use nakara::prelude::*;

pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        // nakara:routes:end
    ]
}
```

`make:controller posts` writes `src/controllers/posts.rs`, adds `pub mod posts;` here, and adds `Box::new(posts::PostsController),` above the marker. An application that does not use modules never gets `src/modules/`.

A project made before this registry existed has no marker in `src/controllers/mod.rs`. `make:controller` then keeps registering in `src/modules/mod.rs`, so nothing breaks.

## src/modules/

Application code can also be grouped by feature. The first `make:module blog` creates `src/modules/mod.rs`, declares it in `src/lib.rs`, and adds `.routes(crate::modules::routes())` to `src/kernel.rs`. In an HTTP project, `mod.rs` is the registry of the controllers inside modules:

```rust
use nakara::prelude::*;

pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        // nakara:routes:end
    ]
}
```

`make:controller --module blog` adds a `Box::new(...)` entry above this marker. `make:module blog` creates `src/modules/blog/mod.rs` and adds `pub mod blog;`. Inside a module, generators write either one file per kind (`--single`, for example `blog/controller.rs`) or a folder (`--folder`, for example `blog/controllers/post.rs`). In the `worker`, `scheduler`, and `console` profiles, `mod.rs` holds `all()`, a list of application providers, instead of `routes()`. See [Modules](/basics/modules/).

## Top-level generated folders

Without `--module`, generators write to a folder named after the kind. The first time, they also declare the folder in `src/lib.rs` (`src/providers/` is already declared):

| Command | File |
| --- | --- |
| `make:controller posts` | `src/controllers/posts.rs` |
| `make:service Mailer` | `src/services/mailer.rs` |
| `make:model user` | `src/models/user.rs` |
| `make:middleware audit` | `src/middleware/audit.rs` |
| `make:provider audit_trail` | `src/providers/audit_trail.rs` |
| `make:event UserRegistered` | `src/events/user_registered.rs` |
| `make:listener SendWelcomeEmail UserRegistered` | `src/listeners/send_welcome_email.rs` |
| `make:validation StorePost` | `src/validations/store_post.rs` |

`make:listener` also registers the listener in `src/listeners/mod.rs`. Both folders need the `events` feature. See [Application events](/digging-deeper/events/#application-events).

Middleware always goes to `src/middleware/`, because routes of every module share it. See [Middleware](/basics/middleware/).

## src/database/

Present when `database` is enabled. `mod.rs` defines `ApplicationDatabase`, the source that `DatabaseProvider::source` receives in `providers/mod.rs`. It hands the framework the application's migrations and seeders:

```rust
nakara::database::migrations![
    // nakara:items:end
];
```

`make:migration` and `make:seeder` write a file into `migrations/` or `seeders/` and add it to the list. Migrations run in name order. Seeders run in list order. See [Migrations](/database/migrations/).

## Registry markers

Every list that tools edit ends with a marker comment:

| Marker | File | Edited by |
| --- | --- | --- |
| `// nakara:modules:end` | `src/lib.rs` | `nakara add`, `nakara remove` |
| `// nakara:configs:end` | `src/config/mod.rs` | `nakara add`, `nakara remove` |
| `// nakara:imports:end` | `src/providers/mod.rs` | `nakara add`, `nakara remove` |
| `// nakara:providers:end` | `src/providers/mod.rs` | `nakara add`, `nakara remove`, `make:provider` |
| `// nakara:routes:end` | `src/controllers/mod.rs`, `src/modules/mod.rs` | `make:controller` |
| `// nakara:items:end` | `src/database/migrations/mod.rs`, `src/database/seeders/mod.rs`, `src/jobs/mod.rs`, `src/listeners/mod.rs`, `src/schedules/mod.rs` | `make:migration`, `make:seeder`, `make:job`, `make:listener`, and the `make:*-table` commands. `src/schedules/mod.rs` is edited by hand. |

Tools insert lines directly above the marker and leave the rest of the file alone, so you can add entries by hand anywhere in the list. Do not delete a marker. Without it, `make:controller` and the other tools stop with an error that tells you to restore it.

Nothing is discovered at build time. A file that is not listed in a registry is not compiled into the application.
