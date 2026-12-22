# Package install declarations

`nakara new`, `nakara add`, and `nakara package:add` copy files into an application. Those files belong to the package that needs them, not to the CLI. Each package keeps them in its own `stubs/` directory and lists them in `[package.metadata.nakara.install]` of its Cargo.toml. Official crates and third-party packages use the same format.

The CLI reads declarations with `cargo metadata` and never runs package code. It writes plain Rust into the application, so registration stays explicit and there is no build-time discovery.

## Where the files live

| Owner | Stubs |
| --- | --- |
| `nakara-cli` | Application skeleton only: `src/lib.rs`, `src/providers/mod.rs`, `src/config/mod.rs` (`cli/stubs/`) |
| `nakara-core` | `console` profile: `kernel.rs`, `modules.rs`, `make/service.stub` |
| `nakara-http` | `http` profile: `kernel.rs`, `modules.rs`, `make/module.stub`, `make/controller.stub`, `make/middleware.stub` |
| `nakara-queue` | `config.rs`, `jobs/mod.rs`, `worker` profile, `make/job.stub` |
| `nakara-schedule` | `config.rs`, `schedules/mod.rs`, `scheduler` profile |
| `nakara-database` | `config.rs`, `mod.rs`, `migrations/mod.rs`, `seeders/mod.rs`, `make/migration.stub`, `make/seeder.stub` |
| `nakara-redis`, `nakara-cache`, `nakara-session`, `nakara-authentication`, `nakara-storage` | `config.rs` |

`make:migration`, `make:seeder`, `make:model`, `make:job`, `make:module`, `make:controller`, `make:middleware`, and `make:service` read their `make/*.stub` and registry stubs with `include_str!`. The registry that `nakara add database` creates is therefore the same file that `make:migration` expects.

## Format

```toml
[package.metadata.nakara.install]
# Packages whose provider and config lines must come first when present.
after = ["nakara-redis"]
# Driver choices, each listing the facade features it enables. A package with
# drivers must name a `default_driver`: it is used when none is chosen, so at
# least one driver is always active. The CLI asks for at least one, and
# `exclusive = true` lets it pick exactly one, for example a server.
drivers = { smtp = { features = ["mail", "mail-smtp"] }, log = { features = ["mail"] } }
default_driver = "log"
# Each driver brings the piece of the config file that sets it up, and its
# own `.env.example` lines. The config stub holds `{drivers}` (the pieces of
# the chosen drivers, in name order) and `{default}` (the entry name of the
# first chosen driver in `default_order`, else of `default_driver` when chosen,
# else of the first chosen driver). `default_order` lists driver names, for
# example `["session", "token"]` so the guard `web` is the default when both
# are chosen. A config with a second list, such as the guards of
# `authentication`, adds `{guards}` and a `guards = "drivers/<name>.guard.rs"`
# fragment per driver. `entry`
# names the driver's entry in the config when it differs from the driver
# name, such as the `pgsql` connection of the `postgres` driver. `{default}`
# also works in the package's `env` lines. A driver looks like this:
#   postgres = { features = ["database", "database-postgres"], config = "drivers/postgres.rs", entry = "pgsql", env = ["DB_HOST=127.0.0.1"] }
# stubs/config.rs -> src/config/mail.rs, plus the entry `mail::mail,` in
# `nakara::core::configs![...]` of src/config/mod.rs. The stub defines
# `pub fn mail()`, the loader named like the config.
config = { name = "mail", stub = "config.rs" }
# One import and one `vec!` entry in src/providers/mod.rs. `name` is the
# module's `Provider::name()`. `{depends_on}` becomes
# `.depends_on(&["redis"])` for the present `after` packages that declare a
# provider name, or nothing when none is present.
provider = { name = "mail", import = "use nakara_mailer::MailProvider;", entry = "Box::new(MailProvider::new(){depends_on})," }
# `pub mod mail;` in src/lib.rs, for files under src/mail/.
module = "mail"
# Further files, created only when missing.
files = [{ stub = "mail/mod.rs", path = "src/mail/mod.rs" }]
# Appended to .env.example when the key is missing.
env = ["MAIL_MAILER=log"]

# Optional: a kernel for `nakara new --profile <name>`.
[package.metadata.nakara.install.profile]
name = "worker"
kernel = "kernel.rs"
modules = "modules.rs"
```

Every key is optional. Unknown keys are rejected, so a typo fails instead of being ignored.

## Rules the CLI enforces

A declaration comes from a dependency, so the CLI treats it as untrusted input.

- Stub paths are relative paths without `..`. After symlinks are resolved they must still point inside `stubs/`. Each stub is at most 256 KiB.
- `files[].path` must be a `.rs` file under `src/`. It may not be a skeleton file such as `src/lib.rs`, `src/kernel.rs`, or `src/providers/mod.rs`.
- `config.name` and `module` are snake_case identifiers.
- `provider.import` is one `use ...;` line, and `provider.entry` is one expression followed by `,`. Neither may contain an `nakara:` marker. `provider.entry` contains `{depends_on}` at most once, and `provider.name` is 1-64 characters of `a-z`, `0-9`, `_`, or `-`.
- `env` entries are `KEY=value` with an upper-case key.
- Two packages may not declare the same config, module, file, or profile.
- `after` lists may not form a cycle.

## Install order

Packages are sorted so that each one comes after the present packages in its `after` list. Ties are broken by package name. Provider entries and config lines follow this order, because a module initializes after the modules listed before it. `nakara new --with a,b` and `nakara new` followed by `nakara add b a` therefore produce the same files.

`after` also fills `{depends_on}`: the provider names of the present `after` packages, sorted. Commands that start only their own module (`cache:clear`, `queue:failed`, `session:prune`) then start the connection modules it uses. Because `depends_on` on a module that is not registered fails at startup, every `add`, `remove`, and `package:add` rewrites the generated entries of the other packages to match the new set. A line the CLI generated is recognized with any `depends_on` list; an entry edited in any other way is left alone, with a note when its list should change. `remove` refuses while a hand-edited `depends_on` still names a removed module, and `doctor` reports generated entries whose list does not match the enabled packages.

## Removing

`nakara remove <feature>` removes exactly the lines a declaration inserted. It deletes a generated file only while the file still equals its stub, so edited files are kept and reported. It refuses to continue when a hand-edited line still uses the package. For example, it refuses when `CacheProvider::new().depends_on(..)` remains in `providers/mod.rs`.

The application's profile is stored in `[package.metadata.nakara] profile`. When a removed package provides that profile, an unchanged kernel switches to the `console` profile. An edited kernel makes the command stop, so the developer can move it by hand.

## Third-party packages

```bash
nakara package:add nakara-mailer               # from crates.io
nakara package:add nakara-mailer --path ../mailer
```

`package:add` runs `cargo add`, resolves the new dependency graph, and wires every newly added package that has a declaration. If a declaration is invalid, the CLI restores Cargo.toml and Cargo.lock and leaves the project unchanged.
