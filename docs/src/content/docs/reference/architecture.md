---
title: Architecture
description: How Nakara's crates fit together, how a process starts, and which rules keep a build small.
---

Nakara is a set of crates behind one facade crate, `nakara`. Every feature is its own crate and its own Cargo feature, so an application compiles only what it uses: an HTTP API, a queue worker, a scheduler, a console tool, or any mix of them.

## Design principles

These ideas shape every part of the framework:

- **Use only what you need.** Each feature can be added, replaced, or left out. A queue worker does not carry a web server, and an API without sessions does not carry session code.
- **No hidden magic.** The code that wires your application together lives in your project as plain Rust. Nothing is discovered at build time, so you can read and change every registration.
- **Built-in drivers, open contracts.** Each feature ships the usual backends, such as Redis, a database, or files. When you need another backend, you implement a small trait in your application and register it.
- **One process, one job.** HTTP servers, workers, schedulers, and console commands start only the services they use.
- **Safe by default.** Secrets, tokens, and connection URLs never appear in logs or error messages. Configuration errors name the setting, never its value.
- **Settings stay with the driver.** A setting that belongs to one driver, such as the session table, lives in that driver's config. Required settings are checked only for the driver you actually use.

## Crates

| Crate | Purpose |
| --- | --- |
| `nakara-core` | Application lifecycle, config loading, container, providers, console kernel, `make:service` and `make:provider`, correlation IDs, and the redaction policy for logs |
| `nakara-http` | Server-neutral request and response types, router, middleware, extractors, `HttpError`, and `HttpKernel`. Axum and Actix Web adapters sit behind features |
| `nakara-database` | SQLx and SeaQuery for SQLite, PostgreSQL, MySQL, and MariaDB: query builder, models, relationships, migrations, seeders |
| `nakara-authentication` | `token`, `session`, and `basic` guards, and the `auth` and `guest` middleware |
| `nakara-authorization` | `Gate` and `Policy` checks, and the `can`, `abilities`, and `ability` middleware |
| `nakara-session` | Sessions with `database`, `redis`, `file`, `array`, and encrypted `cookie` drivers, plus CSRF |
| `nakara-validation` | The `Validate` derive, conditional and file rules, database rules, and the `make:validation` generator |
| `nakara-hash` | Argon2id, bcrypt, and scrypt password hashing |
| `nakara-crypt` | AES-256-GCM encryption with `APP_KEY` |
| `nakara-events` | `Emitter` and `EventProvider` for application events with async listeners, plus `make:event` and `make:listener` |
| `nakara-queue` | Jobs, retries, backoff, failed jobs, and the worker |
| `nakara-schedule` | Cron tasks with IANA timezones, overlap leases, and one-server claims |
| `nakara-cache` | `array`, `file`, `database`, and `redis` stores |
| `nakara-redis` | Named Redis connections |
| `nakara-storage` | Named disks: `local` and `s3` |
| `nakara-mail` | `smtp`, `sendmail`, `log`, `array`, and `fail` transports |
| `nakara-view` | MiniJinja templates |
| `nakara-logging` | The `tracing` subscriber and the one-line request log |
| `nakara` | The facade. Re-exports `nakara-core` as `nakara::core` and every other crate behind a feature, such as `nakara::database` |
| `nakara-cli` | The `nakara` command: `new`, `add`, `remove`, `package:add`, `doctor`, `about` |

Applications depend on `nakara` only. See [Cargo Features](/reference/features/) for the feature names.

## Dependency rules

These rules keep each crate optional:

1. **Only `nakara-core` is shared.** Every process kind needs it and nothing else. `nakara-http` is a transport like any other: only crates that exist to serve HTTP depend on it (`nakara-session`, `nakara-authentication`).
2. **Crates usable outside HTTP depend only on core.** `nakara-database`, `nakara-queue`, `nakara-cache`, `nakara-hash`, `nakara-schedule`, `nakara-storage`, `nakara-mail`, and `nakara-view` compile without a web server.
3. **Contracts plus built-in drivers.** A crate that needs a backend defines a trait for it (for example `SessionStore`, `Cache`, `UserProvider`, `Storage`) and ships the usual drivers. A driver that needs an external library sits behind a feature of that crate, so applications that do not pick it do not compile the library.
4. **Coupling between crates is optional.** When one crate offers a part built on another, that part sits behind a feature, and the facade enables it only when both features are on. For example, the session `database` driver calls a `SessionDatabase` trait, and `nakara-database` implements it only when `session` and `database` are both enabled. These connections are the [bridge features](/reference/features/#bridge-features).
5. **Connections are shared by name, not by crate.** `nakara-database` and `nakara-redis` bind their connections in the container: the default one without a name and every connection under its name. A cache, session, or queue store asks the container for the library type by name, so it does not depend on `nakara-redis` or `nakara-database`.

A worker built with `features = ["logging", "database-sqlite", "queue", "cache", "hash-argon2id"]` contains neither `nakara-http` nor Axum. Projects created with `nakara new --with queue` or `--with schedule` (and no `http`) are built this way.

## Process kinds

Every application is one binary whose entry point is `ConsoleKernel`. Each command declares the execution mode it runs in:

| Mode | Example commands | Kernel |
| --- | --- | --- |
| `Http` | `serve` | `HttpKernel`, plugged into the console kernel by `.serve(http)` |
| `Worker` | `queue:work` | `ConsoleKernel` |
| `Scheduler` | `schedule:work`, `schedule:run` | `ConsoleKernel` |
| `Console` | `migrate`, `cache:clear`, your own commands | `ConsoleKernel` |

Providers declare the modes they take part in with `Provider::modes()`. HTTP-only providers, such as `SessionProvider`, are skipped in a worker.

A command can start only part of the provider graph with `ProviderSelection::Only(&["queue"])`, plus those providers' dependencies. `cache:clear` and `session:prune` use this, so they do not open unrelated connections.

See [Application and Providers](/basics/application/) and [Console Commands](/basics/console/).

## Startup

1. `src/main.rs` calls `app::run()` in `src/lib.rs`.
2. `config::register` adds one loader per file in `src/config/`. `Application::builder().build()` loads `.env` with `dotenvy`; variables already in the process environment win.
3. The console kernel chooses the command from the arguments, or the default command of the profile.
4. If the command has a mode, the provider lifecycle runs: `init` (async, in dependency order), `register`, `boot`, then the command, then `shutdown` in reverse order. `shutdown` runs once for every provider whose `init` succeeded, even when a later step fails.
5. For `serve`, `HttpKernel` builds the routes after every provider has booted, then hands one `HttpService` to the server adapter.

Configs load lazily: a loader runs the first time a provider asks for its config, and `Configuration::validate` checks the value then. A required value of a driver is checked only when that driver is in use. Errors name the variable and never its value. See [Configuration](/getting-started/configuration/).

## Task scopes

Some services are available without passing a handle, such as `Db`, `Model::query()`, and the `View` facade. They work because a provider registers a task scope in the container. The HTTP kernel, queue worker, scheduler, and console kernel run each request, job, task, or command inside `Container::scoped`, which enters every registered scope.

`tokio::spawn` does not carry these scopes. Wrap spawned work with `container.scoped(..)` when it uses them.

## Correlation and redaction

A `CorrelationId` follows the work it belongs to. HTTP requests read a safe incoming `x-request-id` or create one, and return it in the response. Jobs dispatched during a request carry the ID to the worker. Log spans for requests and jobs record it as `correlation_id`.

`nakara::core::telemetry` holds the redaction functions that every framework crate uses before logging a URL, header, field, or free text. Headers and bodies are never logged. See [Logging](/basics/logging/).

## Generated code

The CLI writes plain Rust into the application and never generates code at build time:

- Registration is explicit. Configs, providers, controllers, migrations, and jobs are listed in Rust files, above `// nakara:*:end` markers that `nakara add`, `nakara remove`, and the `make:*` generators edit.
- The files a feature adds belong to that feature's crate. Each crate keeps them in its `stubs/` directory and declares them in `[package.metadata.nakara.install]` of its `Cargo.toml`. Third-party packages use the same format. See [Writing Packages](/reference/packages/).
- Generators run from the application binary (`cargo run -- make:controller ...`), because each crate owns its commands. The CLI owns only the project skeleton.

The resulting layout is described in [Directory Structure](/getting-started/directory-structure/).

## Integrations

Backends the framework does not ship, such as a session store on DynamoDB or an external API, live in the application. Implement the framework trait and register it with the provider's `extend` hook, for example `SessionProvider::extend(kind, factory)`. Keep integration settings in a typed config under `src/config/`, so factories read config values instead of environment variables.

## Good practices

- Never log credentials, tokens, secrets, or database URLs. Pass values through the redaction functions in `nakara::core::telemetry` before logging them.
- Write queue jobs and scheduled tasks so that running them twice does no harm. Retries, crashes, and daylight saving changes can all cause a second run.
- Keep transactions explicit and short.
