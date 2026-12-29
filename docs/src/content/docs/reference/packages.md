---
title: Writing Packages
description: Declare the files, config, provider, drivers, and env lines that the nakara CLI installs for your package.
---

`nakara new`, `nakara add`, and `nakara package:add` copy files into an application. Those files belong to the package that needs them, not to the CLI. A package keeps them in its own `stubs/` directory and lists them in `[package.metadata.nakara.install]` of its `Cargo.toml`. Official crates and third-party packages use the same format.

The CLI reads declarations with `cargo metadata` and never runs package code. It writes plain Rust into the application, so registration stays explicit and nothing is discovered at build time.

## A minimal package

```text
nakara-mailer/
  Cargo.toml
  src/lib.rs
  stubs/
    config.rs
```

```toml
[package.metadata.nakara.install]
config = { name = "mailer", stub = "config.rs" }
provider = { name = "mailer", import = "use nakara_mailer::MailerProvider;", entry = "Box::new(MailerProvider::new())," }
env = ["MAILER_API_KEY="]
```

`stubs/config.rs` defines the loader, named like the config, as a struct literal:

```rust
use nakara::core::env::{self, EnvError};
use nakara_mailer::MailerConfig;

pub fn mailer() -> Result<MailerConfig, EnvError> {
    Ok(MailerConfig {
        api_key: env::string("MAILER_API_KEY").into(),
    })
}
```

Installing this package:

- copies `stubs/config.rs` to `src/config/mailer.rs`,
- adds `mailer::mailer,` to `nakara::core::configs![...]` in `src/config/mod.rs`,
- adds the import and the `vec!` entry to `src/providers/mod.rs`,
- appends `MAILER_API_KEY=` to `.env.example` if the key is missing.

## Fields

Every field is optional. Unknown fields are rejected, so a typo fails instead of being ignored.

| Field | Type | Effect |
| --- | --- | --- |
| `config` | `{ name, stub }` | Writes `src/config/<name>.rs` from the stub and registers `<name>::<name>` in `src/config/mod.rs` |
| `provider` | `{ name, import, entry }` | Adds one `use` line and one `vec!` entry to `src/providers/mod.rs` |
| `module` | string | Adds `pub mod <module>;` to `src/lib.rs`, for files under `src/<module>/` |
| `files` | `[{ stub, path }]` | Copies further files, only when they are missing |
| `env` | `["KEY=value"]` | Appended to `.env.example` when the key is missing |
| `after` | `["crate-name"]` | Packages whose provider and config lines must come first when present |
| `drivers` | table of drivers | Driver choices the CLI offers |
| `default_driver` | string | Driver used when none is chosen |
| `default_order` | `["driver"]` | Order in which `{default}` is picked from the chosen drivers |
| `exclusive` | bool | Only one driver may be chosen, such as an HTTP server |
| `profile` | `{ name, kernel, modules? }` | A kernel that `nakara new` writes when its features select this profile |

Stub paths are relative to the package's `stubs/` directory.

### `provider`

```toml
provider = { name = "cache", import = "use nakara::cache::CacheProvider;", entry = "Box::new(CacheProvider::new(){depends_on})," }
```

- `name` is the provider's `Provider::name()`. Other packages use it in `.depends_on(&[...])`.
- `import` is one `use ...;` line.
- `entry` is one expression followed by `,`. `{depends_on}` in it becomes `.depends_on(&["redis"])`, naming the present `after` packages that declare a provider, or nothing when none is present.

### `profile`

```toml
[package.metadata.nakara.install.profile]
name = "worker"
kernel = "kernel.rs"
modules = "modules.rs"
```

`kernel` becomes `src/kernel.rs`. `modules`, when given, becomes `src/modules/mod.rs` and is declared in `src/lib.rs`. The `http` profile leaves it out, because `make:module` creates `src/modules/` on first use. The chosen profile is stored in `[package.metadata.nakara] profile` of the application's `Cargo.toml`.

## Drivers

A package with backends lists them as drivers. Each driver names the facade features it enables:

```toml
[package.metadata.nakara.install]
drivers = { log = { features = ["mail"], config = "drivers/log.rs" }, smtp = { features = ["mail", "mail-smtp"], config = "drivers/smtp.rs", env = ["MAIL_HOST=localhost"] } }
default_driver = "log"
config = { name = "mail", stub = "config.rs" }
env = ["MAIL_MAILER={default}"]
```

Driver fields:

| Field | Effect |
| --- | --- |
| `features` | Facade features turned on when the driver is chosen |
| `config` | Stub with this driver's piece of the config file |
| `guards` | Stub with entries for a second list in the config, written where the config stub holds `{guards}` |
| `entry` | Name of the driver's entry in the config when it differs from the driver name, such as `pgsql` for the `postgres` driver |
| `env` | `.env.example` lines added when the driver is chosen |
| `dependencies` | Third-party crates the driver exposes to application code, copied into the application's `[dependencies]`, for example `redis = { version = "0.27", features = ["tokio-comp"] }` |

Rules:

- A package with drivers must name a `default_driver`. It is used when none is chosen, so at least one driver is always active.
- Choosing a driver only adds features. The application's config still names the active driver, so several backends can be compiled at once.
- With `exclusive = true`, the CLI asks for a single choice and rejects a second.

### Placeholders

The config stub can hold placeholders that the CLI fills from the chosen drivers:

| Placeholder | Becomes |
| --- | --- |
| `{drivers}` | The `config` fragments of the chosen drivers, in name order |
| `{guards}` | The `guards` fragments of the chosen drivers |
| `{default}` | The entry name of the default driver |

`{default}` is the entry of the first chosen driver in `default_order`; else of `default_driver` when it is chosen; else of the first chosen driver. `{default}` also works in the package's own `env` lines.

For example, `nakara-authentication` uses `default_order = ["session", "token"]`, so the `web` guard is the default when both are chosen. `nakara-database` gives its `postgres` driver `entry = "pgsql"`:

```toml
postgres = { features = ["database", "database-postgres"], config = "drivers/postgres.rs", entry = "pgsql", env = ["DB_HOST=127.0.0.1", "DB_PORT=5432"] }
```

A config stub without `{drivers}` is copied as it is.

## Rules the CLI enforces

A declaration comes from a dependency, so the CLI treats it as untrusted input:

- Stub paths are relative and contain no `..`. After symlinks are resolved they must still point inside `stubs/`. Each stub is at most 256 KiB.
- `files[].path` must be a `.rs` file under `src/`, and may not be a skeleton file: `src/main.rs`, `src/lib.rs`, `src/kernel.rs`, `src/providers/mod.rs`, `src/config/mod.rs`, or `src/modules/mod.rs`.
- `config.name` and `module` are snake_case identifiers.
- `provider.import` is one `use ...;` line and `provider.entry` is one expression followed by `,`. Neither may contain a `nakara:` marker. `entry` contains `{depends_on}` at most once.
- `provider.name` is 1 to 64 characters of `a-z`, `0-9`, `_`, or `-`.
- `env` entries are `KEY=value` with an upper-case key.
- Two packages may not declare the same config, module, file, or profile.
- `after` lists may not form a cycle.

## Install order

Packages are sorted so each one comes after the present packages in its `after` list. Ties are broken by package name. Provider entries and config lines follow this order, because a provider initializes after the providers listed before it. `nakara new --with a,b` and `nakara new` followed by `nakara add b a` therefore produce the same files.

`after` also fills `{depends_on}` with the provider names of the present `after` packages, sorted. Commands that start only their own provider, such as `cache:clear` or `session:prune`, then also start the connections it uses.

A `depends_on` naming a provider that is not registered fails at startup. Every `add`, `remove`, and `package:add` therefore rewrites the generated entries of the other packages to match the new set:

- A line the CLI generated is recognized with any `depends_on` list and rewritten.
- A line edited in any other way, for example with an added `.extend(..)`, is left alone, with a note when its list should change.
- `nakara doctor` reports generated entries whose list does not match the enabled packages.

## Removing

`nakara remove <feature>` removes exactly the lines a declaration inserted.

- A generated file is deleted only while it still equals its stub. Edited files are kept and reported.
- The command refuses to continue when a hand-edited line still uses the package, for example `CacheProvider::new().depends_on(..)` left in `src/providers/mod.rs`.
- When the removed package provides the application's profile, an unchanged kernel switches to the `console` profile. An edited kernel stops the command, so you can move it by hand.

## Installing a third-party package

```bash
nakara package:add nakara-mailer                    # from crates.io
nakara package:add nakara-mailer --path ../mailer   # from a local directory
nakara package:add nakara-mailer --features smtp    # with package features
```

`package:add` runs `cargo add`, resolves the new dependency graph, and wires every newly added package that has a declaration. If a declaration is invalid or wiring fails, the CLI restores `Cargo.toml` and `Cargo.lock` and leaves the project unchanged.

## Official packages as examples

The framework crates use the same format. Read their `Cargo.toml` and `stubs/` for working declarations:

| Crate | Shows |
| --- | --- |
| `nakara-redis` | `config`, `provider`, and `env` only |
| `nakara-mail` | Drivers with `config` fragments and `{default}` in `env` |
| `nakara-cache` | `after = ["nakara-redis"]` and `{depends_on}` |
| `nakara-database` | Driver `entry` names and driver `env` lines |
| `nakara-authentication` | `{guards}` fragments and `default_order` |
| `nakara-http` | `exclusive` drivers and the `http` profile |
| `nakara-queue`, `nakara-schedule` | The `worker` and `scheduler` profiles |
