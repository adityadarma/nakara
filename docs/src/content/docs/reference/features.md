---
title: Cargo Features
description: Every Cargo feature of the nakara facade crate, what it enables, and which ones the CLI manages for you.
---

Applications depend on one crate, `nakara`, with `default-features = false` and a list of features. Each feature pulls in one framework crate or one driver, so a build contains only what the application uses. A worker built without `http` has no HTTP code in it.

`nakara new`, `nakara add`, and `nakara remove` edit this list for you. A project created with `--profile http --with database --driver database=sqlite` gets:

```toml
[dependencies]
nakara = { path = "...", default-features = false, features = ["database", "database-http", "database-sqlite", "http", "http-axum"] }
```

## Default and full

| Feature | Enables |
| --- | --- |
| `default` | `logging` |
| `full` | Every crate and driver: `logging`, `http-axum`, `view`, `view-http`, `database`, `database-sqlite`, `database-postgres`, `database-mysql`, `hash-argon2id`, `hash-bcrypt`, `hash-scrypt`, `crypt`, `events`, `authorization`, `session`, `authentication`, `authorization-authentication`, `validation-database`, `queue`, `schedule`, `storage`, `storage-s3`, `mail-smtp`, `mail-sendmail`, `cache`, `redis` |

Generated projects turn `default` off, so logging is present only when you choose it. `full` is meant for trying the framework and for documentation builds, not for applications.

## Features by area

### Core and logging

| Feature | Enables |
| --- | --- |
| `logging` | `nakara-logging`, the `tracing` subscriber configured by `LOG_LEVEL`, `LOG_FORMAT`, and `LOG_COLOR`. See [Logging](/basics/logging/) |

`nakara-core` (application, providers, container, config, console) is always included.

### HTTP

| Feature | Enables |
| --- | --- |
| `http` | `nakara-http`: kernel, router, middleware, extractors, and the `make:module`, `make:controller`, `make:middleware` generators. It has no server |
| `http-axum` | `http` plus the Axum server, `nakara::http::AxumAdapter` |
| `http-actix` | `http` plus the Actix Web server, `nakara::http::ActixAdapter` |

With both servers enabled, the kernel uses Axum. Select Actix with `HttpKernel::adapter(ActixAdapter)`. The CLI lets you pick only one server.

### Database

| Feature | Enables |
| --- | --- |
| `database` | `nakara-database`: connections, query builder, models, migrations, seeders, and their generators. It has no SQL driver on its own |
| `database-sqlite` | SQLite through SQLx |
| `database-postgres` | PostgreSQL through SQLx |
| `database-mysql` | MySQL and MariaDB through SQLx |

Enable at least one `database-*` driver.

### Security

| Feature | Enables |
| --- | --- |
| `hash` | `nakara-hash` without an algorithm. With `database`, it also enables `#[column(hashed)]` |
| `hash-argon2id`, `hash-bcrypt`, `hash-scrypt` | `hash` plus that algorithm |
| `crypt` | `nakara-crypt`, AES-256-GCM encryption with `APP_KEY` |
| `session` | `nakara-session` (also enables `http`). With `authentication`, it also enables the `session` guard; with `database`, it binds the SQL store for the `database` session driver |
| `authentication` | `nakara-authentication` with `token`, `session`, and `basic` guards (also enables `http`) |
| `authorization` | `nakara-authorization`, ability checks |

Enable at least one `hash-*` algorithm when you use `hash`.

### Background work and services

| Feature | Enables |
| --- | --- |
| `queue` | `nakara-queue`. With `database`, also the SQL queue store |
| `schedule` | `nakara-schedule` |
| `events` | `nakara-events`, `Emitter` and `EventProvider` for application events, plus `make:event` and `make:listener` |
| `cache` | `nakara-cache`. With `database`, also the SQL cache store |
| `redis` | `nakara-redis`, named Redis connections. Also turns on the built-in `redis` drivers of `session`, `cache`, `queue`, and `schedule` when those are enabled |
| `storage` | `nakara-storage` with the `local` disk |
| `storage-s3` | `storage` plus the `s3` disk |
| `mail` | `nakara-mail` with the `log`, `array`, and `fail` transports |
| `mail-smtp` | `mail` plus the `smtp` transport |
| `mail-sendmail` | `mail` plus the `sendmail` transport |
| `view` | `nakara-view`, MiniJinja templates |
| `validation` | `nakara-validation`, the `Validate` derive and rules, plus `make:validation` |

## Bridge features

A bridge connects two features that work alone. It is listed in `[package.metadata.nakara] bridges` of the facade crate.

| Bridge | Enables | Waits for |
| --- | --- | --- |
| `database-http` | `nakara::database::observe_queries_http`, middleware that warns about repeated queries | `database`, `http` |
| `view-http` | The `Html` response type and `ViewManager::html` | `view`, `http` |
| `view-session` | `csrf`, `status`, `error` and `errors` on every page | `view-http`, `session` |
| `view-authentication` | `ViewProvider::share_user`, which puts `auth.user` on every page | `view-http`, `authentication` |
| `validation-http` | `ValidJson<T>` | `validation`, `http` |
| `validation-multipart` | `ValidMultipart<T>` and file rules | `validation-http` |
| `validation-session` | `ValidForm<T>` flashes errors and redirects back | `validation-http`, `session` |
| `validation-database` | `unique` and `exists` rules. With `database`, also binds the SQL adapter | `validation-http`, `database` |
| `authentication-database` | The SQL user provider for the guards (also enables `hash`) | `authentication`, `database` |
| `authorization-authentication` | The `Authz` extractor and the `can`, `abilities`, and `ability` middleware, which read what `auth` accepted | `authorization`, `authentication` |

The CLI manages bridges itself:

- `nakara new` and `nakara add` turn a bridge on once every feature it needs is on. Adding `view` to an HTTP project adds `view-http` too.
- A bridge that was already possible but is off was turned off on purpose, so `nakara add` leaves it off. Only bridges that the command makes possible are turned on.
- `nakara remove` turns a bridge off when one of its features goes.
- Interactive pickers do not list bridges, but `--with` accepts them.

`validation-database` works with your own ORM, so it does not enable `database`. When `database` is on as well, the CLI still waits for it, so the SQL adapter is added as soon as both are present. With another ORM, implement `ValidationDatabase` and bind your own `ValidationDatabaseService`.

## Choosing features by hand

You can edit the feature list in `Cargo.toml` directly. Two things are worth knowing:

- Editing features does not write config files or provider lines. Prefer `nakara add <feature>`, which also writes `src/config/<name>.rs`, registers the provider, and appends `.env.example` lines.
- Run `nakara doctor` afterwards. It reports missing configs, provider lines, and modules, and generated provider entries whose `depends_on` list no longer matches the enabled packages.

See [The nakara CLI](/getting-started/cli/) for the commands and [Writing Packages](/reference/packages/) for how packages declare their drivers.
