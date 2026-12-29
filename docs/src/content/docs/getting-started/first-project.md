---
title: Your First Project
description: Create an HTTP application with nakara new, run its migrations, start the server, and add a controller.
---

This walkthrough creates an HTTP application with a SQLite database, starts the server, and adds a controller that answers a request. It assumes the `nakara` CLI is installed. See [Installation](/getting-started/installation/).

## Create the project

```bash
nakara new blog --profile http --with database --driver database=sqlite
```

The arguments:

- `blog` is the project name and the directory the CLI creates. The directory must not exist yet.
- `--profile http` makes `serve` the default command. It is also the default when you leave the flag out. The other profiles are `worker`, `scheduler`, and `console`. See [Profiles](/getting-started/introduction/#profiles).
- `--with database` enables the `database` feature. Separate several features with commas (`--with database,session`) or repeat the flag.
- `--driver database=sqlite` picks the SQLite driver. The form is `<package>=<driver>`, and you can repeat it or separate entries with commas.
- The framework comes from crates.io, at the version this CLI was built for. Add `--nakara-version <version>` for another version, or `--nakara-path /path/to/nakara` to use a local checkout.

The first run downloads the framework, so it takes a while. When it finishes, the CLI prints the next steps:

```text
Created /home/you/blog

Next steps:
  cd blog
  cp .env.example .env
  cargo run -- migrate
  cargo run    # start the HTTP server
```

### Interactive selection

If you pass neither `--with` nor `--driver`, `nakara new` asks for the features first and then for the drivers of each feature that has them. Space toggles an entry and enter confirms. A package with one required choice, such as the HTTP server (`axum` or `actix`), shows a single-choice list. When input is not a terminal, for example in CI, the CLI prints numbered lists instead, and you answer with numbers such as `1,3`.

### Defaults when you pick nothing

A package that needs a driver gets its default driver when you choose none. For `nakara new blog --with database`, that is `sqlite`. The HTTP profile uses `axum` unless you pass `--driver http=actix`.

## What was generated

The CLI writes a small, compilable application:

```text
blog/
  .env.example
  .gitignore
  Cargo.toml
  src/
    main.rs
    lib.rs
    kernel.rs
    config/      mod.rs, app.rs, database.rs, server.rs
    providers/   mod.rs
    modules/     mod.rs
    database/    mod.rs, migrations/mod.rs, seeders/mod.rs
```

The `nakara` dependency in `Cargo.toml` lists exactly the features the project uses:

```toml
nakara = { version = "0.1.0", default-features = false, features = ["database", "database-http", "database-sqlite", "http", "http-axum"] }
```

`database-http` is a connector feature. The CLI turned it on because both `database` and `http` are enabled. [Directory Structure](/getting-started/directory-structure/) explains every file.

## Configure the environment

```bash
cd blog
cp .env.example .env
```

For this project `.env.example` contains:

```dotenv
APP_KEY=replace-with-a-random-secret-at-least-32-bytes
APP_TIMEZONE=UTC
DB_CONNECTION=sqlite
DB_DATABASE=app.db
HTTP_HOST=127.0.0.1
HTTP_PORT=3000
```

Replace `APP_KEY` with a random value of at least 32 bytes, for example:

```bash
openssl rand -base64 48 | tr -d '\n'
```

Only services that need the key, such as encryption and cookie sessions, require it. The default `.gitignore` excludes `.env`, so the secret stays out of git. Values already set in the process environment take precedence over `.env`. See [Configuration](/getting-started/configuration/).

## Run the migrations

```bash
cargo run -- migrate
```

The SQLite file `app.db` is created on first use. The new project has no migrations yet, so the command prints `no pending migrations`. Add one later with `cargo run -- make:migration create_posts`. See [Migrations](/database/migrations/).

## Start the server

```bash
cargo run
```

Running without a command starts `serve`, because the profile is `http`. The server listens on `HTTP_HOST:HTTP_PORT`, which defaults to `127.0.0.1:3000`. `cargo run -- serve` does the same thing.

A new project has no routes, so every path answers `404 Not Found` with the JSON body `{"error":{"message":"route not found"}}`:

```bash
curl -i http://127.0.0.1:3000/
```

:::note
The project above does not include logging, so the server prints nothing per request. Add it with `nakara add logging` to get startup messages and one log line per request. See [Logging](/basics/logging/).
:::

## Add a controller

Stop the server, then generate a controller from the application root:

```bash
cargo run -- make:controller posts
```

Without `--module`, the controller goes into `src/controllers/`. The first controller also creates that registry and routes it in `src/kernel.rs`:

```text
Added `pub mod posts;` to /home/you/blog/src/controllers/mod.rs.
Added `pub mod controllers;` to /home/you/blog/src/lib.rs.
Created /home/you/blog/src/controllers/posts.rs.
Registered PostsController in /home/you/blog/src/controllers/mod.rs.
Added `.routes(crate::controllers::routes())` to /home/you/blog/src/kernel.rs.
```

The generated file declares its routes with `#[controller]`:

```rust
use nakara::prelude::*;

/// HTTP routes for posts. Registered in `controllers::routes()`.
pub struct PostsController;

#[controller("/posts")]
impl PostsController {
    #[get("/")]
    async fn index() -> HttpResult<Json<nakara::core::json::Value>> {
        Ok(Json(nakara::core::json::json!([])))
    }
}
```

The generator also adds the controller to `routes()` in `src/controllers/mod.rs`, above the marker:

```rust
pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        Box::new(posts::PostsController),
        // nakara:routes:end
    ]
}
```

Only `#[controller]` declares routes. A controller that is not listed in `routes()` serves nothing.

## Test it

Start the server again and request the new route:

```bash
cargo run
```

```bash
curl -i http://127.0.0.1:3000/posts
```

The response has status `200 OK`, the content type `application/json`, and the body `[]`.

A trailing slash is ignored, so `/posts/` matches the same route.

Add another route by adding a method to the `impl`:

```rust
#[controller("/posts")]
impl PostsController {
    #[get("/")]
    async fn index() -> HttpResult<Json<nakara::core::json::Value>> {
        Ok(Json(nakara::core::json::json!([])))
    }

    #[get("/latest")]
    async fn latest() -> HttpResult<Json<nakara::core::json::Value>> {
        Ok(Json(nakara::core::json::json!({ "title": "Hello, Nakara" })))
    }
}
```

```bash
curl http://127.0.0.1:3000/posts/latest
```

`#[post]`, `#[put]`, `#[patch]`, `#[delete]`, and `#[head]` work the same way. See [Routing](/basics/routing/).

## Group code into a module

Larger features live in a module folder under `src/modules/`. Create the module first, then add parts to it. The first module creates `src/modules/` and routes it in `src/kernel.rs`:

```bash
cargo run -- make:module blog
cargo run -- make:controller post --module blog --folder   # src/modules/blog/controllers/post.rs
cargo run -- make:service --module blog --single           # src/modules/blog/service.rs
cargo run -- make:model post --module blog                 # src/modules/blog/models/post.rs
```

Inside a module you must choose a layout:

- `--single` writes one file named after the kind, such as `controller.rs`. The name is optional and defaults to the module name.
- `--folder` writes `<kinds>/<name>.rs`, such as `controllers/post.rs`, and needs a name.

`make:model` always writes `models/<name>.rs` and takes neither flag. `make:controller`, `make:service`, `make:model`, `make:middleware`, and `make:provider` accept `--force` to overwrite an existing file and `--dry-run` to print what they would do. `make:module` accepts only `--dry-run`, and `make:job` only `--force`. See [Modules](/basics/modules/).

## Add more features

The CLI adds a feature together with its config file, provider, and `.env.example` lines:

```bash
nakara add session --driver session=database --dry-run   # preview
nakara add session --driver session=database
nakara doctor
```

See [The nakara CLI](/getting-started/cli/) for every command.

## Next steps

- [Configuration](/getting-started/configuration/): how `src/config/` reads the environment.
- [Routing](/basics/routing/) and [Requests and Responses](/basics/requests-responses/): write real handlers.
- [Database: Getting Started](/database/getting-started/): connections, queries, and models.
