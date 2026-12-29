---
title: Introduction
description: What Nakara is, how its crates and Cargo features fit together, and the kinds of process it builds.
---

Nakara is a modular web and background-job framework for Rust. Every feature is its own crate and its own Cargo feature, so an application compiles only what it uses. One codebase can be an HTTP API, a queue worker, a scheduler, a console tool, or any mix of these.

:::caution[Status]
Nakara is in development and not production-ready. See [Installation](/getting-started/installation/) to get started.
:::

## The crate and feature model

An application depends on a single facade crate, `nakara`, and turns on features by name:

```toml
[dependencies]
nakara = { version = "0.1.0", default-features = false, features = ["http", "http-axum", "database", "database-sqlite"] }
```

Each package feature enables one framework crate, which you reach through a module of the facade: `nakara::http`, `nakara::database`, `nakara::queue`, and so on. Only `nakara::core` is always present.

The rules that keep builds small:

- Most feature crates depend only on `nakara-core`, and a few also use `nakara-http`. A link between two feature crates, such as database-backed sessions, is an optional dependency behind a connector feature that is turned on only when both sides are enabled.
- A package with several backends exposes each one as a separate driver feature. `database` alone has no SQL driver; you add `database-sqlite`, `database-postgres`, or `database-mysql` (which also serves MariaDB). `hash` needs at least one of `hash-argon2id`, `hash-bcrypt`, or `hash-scrypt`.
- `http` has no server of its own. `http-axum` or `http-actix` adds one.
- A worker-only build contains no Axum or other HTTP code.

The facade enables only `logging` by default, and it has a `full` feature that turns on almost everything, which is useful for exploring. Projects created by `nakara new` set `default-features = false` and list exactly the features they use, so `logging` is part of a new project only when you choose it.

You rarely edit the feature list by hand. The `nakara` CLI adds and removes features together with their config file, provider entry, and `.env.example` lines. See [The nakara CLI](/getting-started/cli/).

## Profiles

A profile decides what the application binary does when it runs without a command. `nakara new` infers it from the features you choose:

| Profile | Chosen when | `cargo run` with no command |
| --- | --- | --- |
| `http` | `http` is on | `serve`, the HTTP server |
| `worker` | `queue` is on, `http` is not | `queue:work`, the queue worker |
| `scheduler` | `schedule` is on, `http` and `queue` are not | `schedule:work`, the scheduler |
| `console` | none of them is on | lists the available commands |

The profile only decides the default command and the shape of `src/kernel.rs`. Every profile can still run every command its features provide, for example `cargo run -- migrate` in an HTTP application or `cargo run -- queue:work` in an application that has both `http` and `queue`.

## Features

| Area | Crate | Summary |
| --- | --- | --- |
| Core | `nakara-core` | Application lifecycle, modules, container, config, console commands, generators |
| HTTP | `nakara-http` | Server-neutral kernel, router, middleware; Axum or Actix Web adapter, chosen with `http-axum` or `http-actix` |
| Database | `nakara-database` | SQLx and SeaQuery for SQLite, PostgreSQL, MySQL/MariaDB; ORM-style models and relations, migrations, seeders |
| Authentication | `nakara-authentication` | `token`, `session`, and `basic` guards |
| Authorization | `nakara-authorization` | Gates, policies, and token abilities |
| Session | `nakara-session` | `database`, `redis`, `file`, `array`, and encrypted `cookie` drivers, plus CSRF |
| Validation | `nakara-validation` | Request validation, multipart, database rules |
| Queue | `nakara-queue` | Jobs with retries, backoff, failed-job handling, stats and health; `sync`, `database`, and Redis drivers |
| Schedule | `nakara-schedule` | Cron scheduler with IANA timezones, overlap leases, one-server claims |
| Cache | `nakara-cache` | `array`, `file`, `database`, and Redis stores |
| Storage | `nakara-storage` | Named disks: local and S3-compatible |
| Mail | `nakara-mail` | SMTP, sendmail, log, array, and fail transports |
| View | `nakara-view` | MiniJinja templates, optional HTML responses |
| Redis | `nakara-redis` | Named Redis connections shared by cache, session, queue, and schedule |
| Hash / Crypt | `nakara-hash`, `nakara-crypt` | Argon2id, bcrypt, scrypt; AES-256-GCM encryption |
| Events | `nakara-events` | Application events with async listeners |
| Logging | `nakara-logging` | `tracing` setup: `compact`, `pretty`, and `json` formats, one line per request |
| CLI | `nakara-cli` | Project manager (the `nakara` binary) |

The full list of facade features, including driver and connector features, is in [Features](/reference/features/).

## Explicit wiring

Generated code is plain Rust that you own. Nothing is discovered at build time: no `build.rs`, no global registry, no scanning of folders. Configs, providers, controllers, migrations, and jobs are each listed once in a registry file, above a `// nakara:*:end` marker. The CLI and the generators insert lines above those markers, and you can edit everything else by hand.

Configuration follows the same idea. Each service has one file in `src/config/` that reads environment variables into a typed struct. The framework fills in defaults and validates the values the first time a service asks for them. See [Configuration](/getting-started/configuration/).

## Two binaries

Nakara has two command-line programs, and they have separate jobs:

- `nakara`, the CLI, manages projects: `new`, `add`, `remove`, `package:add`, and `doctor`. It never runs your application's code.
- Your application binary, run with `cargo run -- <command>`, runs everything else: `serve`, `migrate`, `queue:work`, the `make:*` generators, and your own commands. Each framework crate brings its own commands, so the list depends on the features you enabled. `cargo run -- list` shows it.

## What is ready

The features in the table above are implemented, including:

- the application lifecycle, with providers that start in dependency order and shut down cleanly when startup fails;
- the HTTP kernel with controllers, middleware groups, and Axum or Actix Web;
- several named database and Redis connections, and session, cache, and queue drivers that you can replace;
- opaque, revocable access tokens as the default API authentication, with session login as an option. Nakara does not use JWT or refresh tokens;
- migration locks, cache and session cleanup commands, and request correlation IDs;
- a scheduler with timezones, overlap protection, and one-server runs;
- local and S3 file storage.

## Next steps

- [Installation](/getting-started/installation/): install the CLI and choose where the framework comes from.
- [Your First Project](/getting-started/first-project/): create an HTTP application and add a controller.
- [Directory Structure](/getting-started/directory-structure/): what each generated file does.
- [Architecture](/reference/architecture/): crate dependencies and the rules behind them.
