---
title: The nakara CLI
description: Every nakara command and flag, the interactive lists, dry runs, and how CLI and framework versions relate.
---

The `nakara` binary manages projects. It creates them, turns framework features on and off together with their wiring, installs third-party packages, and checks a project for missing or leftover wiring. It never runs your application's code. It reads package declarations with `cargo metadata`.

Everything else, such as `serve`, `migrate`, `queue:work`, and the `make:*` generators, runs through your application binary with `cargo run -- <command>`. See [Console](/basics/console/).

## Commands

| Command | Purpose |
| --- | --- |
| `nakara new <name>` | Create a project |
| `nakara add [features]` | Enable features and wire them |
| `nakara remove [features]` | Disable features and remove their wiring |
| `nakara package:add <crate>` | Add a third-party package that declares install stubs |
| `nakara doctor` | Show enabled features and missing or leftover wiring |
| `nakara about` | Print the name of the CLI, `Nakara CLI` |
| `nakara --version`, `-v`, `-V` | Print the CLI version |
| `nakara help [command]`, `--help` | Show help |

`add`, `remove`, `package:add`, and `doctor` run in an application root, the directory that holds `Cargo.toml` and `src/main.rs`. Anywhere else they stop with `application not found; run from its root`.

## nakara new

```text
nakara new <name> [--profile <profile>] [--with <features>] [--driver <package=driver>]
                  [--nakara-path <dir> | --nakara-version <v>]
```

| Flag | Meaning |
| --- | --- |
| `<name>` | Project name and the directory to create. It must start with a lowercase letter and contain only lowercase letters, digits, `-`, or `_`. The directory must not exist. |
| `--profile` | `http` (default), `worker`, `scheduler`, or `console`. See [Profiles](/getting-started/introduction/#profiles). |
| `--with` | Features to enable, comma-separated or repeated: `--with database,session` |
| `--driver` | Driver choices as `<package>=<driver>`, comma-separated or repeated: `--driver session=redis` |
| `--nakara-path` | Take the framework from a local checkout of the repository root |
| `--nakara-version` | Framework version from crates.io. Defaults to the version this CLI was built for. Cannot be combined with `--nakara-path`. |

See [Installation](/getting-started/installation/#choose-the-framework-source) for how the source flags combine.

```bash
nakara new shop --profile http --with database,session,cache \
  --driver database=postgres --driver session=redis --driver cache=redis
```

### Drivers

A driver choice enables the features it needs. `--driver session=redis` turns on `session` and `redis`, and `--driver mail=smtp` turns on `mail` and `mail-smtp`, so you do not have to repeat them in `--with`. The built-in drivers are:

| Package | Drivers | Default |
| --- | --- | --- |
| `http` | `axum`, `actix` (pick one) | `axum` |
| `database` | `sqlite`, `postgres`, `mysql`, `mariadb` | `sqlite` |
| `authentication` | `token`, `session`, `basic` | `token` |
| `session` | `array`, `file`, `cookie`, `database`, `redis` | `array` |
| `cache` | `array`, `file`, `database`, `redis` | `array` |
| `queue` | `sync`, `database`, `redis` | `sync` |
| `schedule` | `array`, `redis` | `array` |
| `mail` | `log`, `array`, `fail`, `smtp`, `sendmail` | `log` |
| `storage` | `local`, `s3` | `local` |
| `hash` | `argon2id`, `bcrypt`, `scrypt` | `argon2id` |

A package you enable without choosing a driver gets its default driver, so the project always compiles. You can choose several drivers of one package, except for `http`, which takes exactly one. The generated config then lists an entry for each. Its default entry is the first chosen driver in the package's `default_order`, else the package's default driver if chosen, else the first chosen driver. Only `authentication` sets a `default_order` (`session`, then `token`), so its default guard is `web` (session) if chosen, else `api` (token), else `basic`.

Some drivers also add a third-party dependency to `Cargo.toml`, for example the `redis` crate for the `schedule` and `cache` Redis stores. `nakara add` prints each one as `add dependency <crate> for driver <package>=<driver>`, but not with `--dry-run`. An entry you already have is never overwritten.

Choosing a driver compiles its code and writes its config entry. Which driver runs is still decided by the config, usually through a variable such as `SESSION_DRIVER` or `CACHE_STORE`.

### What new writes

`nakara new` writes `Cargo.toml`, `.gitignore`, `.env.example`, and `src/`, with the kernel of the chosen profile and the config, provider, and files of every enabled package. See [Directory Structure](/getting-started/directory-structure/). It then prints the next steps. `cargo run -- migrate` appears in them only when `database` is enabled.

## nakara add

```text
nakara add [features...] [--driver <package=driver>] [--dry-run]
```

`add` turns on features in `Cargo.toml` and wires each new package:

- writes `src/config/<name>.rs` and its entry in `src/config/mod.rs`
- adds the provider import and entry in `src/providers/mod.rs`, in dependency order
- for packages that own application code, creates their registry, such as `src/jobs/mod.rs` for `queue`, and adds its `pub mod` line to `src/lib.rs`
- adds the package's lines to `.env.example`

```bash
nakara add cache redis
nakara add --driver session=redis --driver mail=smtp
nakara add logging
```

Rules that apply:

- Features that other features imply are added too, and so are default drivers.
- Connector features, such as `database-http` or `authentication-database`, turn on once every feature they connect is enabled. The CLI prints a note such as ``enabled `database-http` (connects `database`, `http`)``. A connector that was already possible but is off stays off, because the CLI assumes you turned it off on purpose.
- When a package needs another one that is present, its provider entry gets a `depends_on` list. `nakara add redis` in a project with `cache` changes `CacheProvider::new()` to `CacheProvider::new().depends_on(&["redis"])`. An entry you edited by hand is left alone, with a note that shows the expected line.
- Naming a feature that is already enabled restores wiring that is missing, for example a deleted config entry.
- Enabling a package that provides a profile, such as `queue` in an HTTP project, does not change `src/kernel.rs`. The CLI prints a note.
- An unknown feature name is an error that lists the valid ones.

## nakara remove

```text
nakara remove [features...] [--dry-run]
```

`remove` turns features off and removes what `add` wrote:

```bash
nakara remove redis
nakara remove session --dry-run
```

It refuses, and changes nothing, when:

- another enabled feature still needs the one you remove, for example `http` while `session` is enabled. The error names the features to remove first.
- a file still uses the package after the generated lines are taken out, for example a hand-written `cache::` reference in `src/config/mod.rs`.
- a hand-edited `depends_on` list in `src/providers/mod.rs` still names the removed provider.
- the project's profile comes from the removed package and `src/kernel.rs` or `src/modules/mod.rs` was edited.

Other effects:

- Driver features of a removed package, such as `database-sqlite`, leave with it. Connector features leave when one of the features they connect goes.
- Generated files that still match their template are deleted. Files you edited are kept with a note, because they are no longer compiled.
- If the profile's package is removed and the kernel was not edited, the kernel switches to the `console` profile.
- `.env` is never changed. When the file exists, the CLI prints a note to remove the variables you no longer use.
- Source files that still use `nakara::<feature>` are listed so you can update them before building.

## Interactive lists

`nakara new` without `--with` and `--driver`, `nakara add` without features or drivers, and `nakara remove` without features show interactive lists in a terminal:

1. A checkbox list of features. Space toggles an entry and enter confirms. Driver features such as `database-sqlite` and connector features are not listed; drivers have their own lists and connectors follow the features they connect.
2. For each chosen feature that has drivers, a list of its drivers with the default ticked. You must keep at least one ticked.
3. For a package that takes exactly one driver, such as the HTTP server, a single-choice list.

`nakara new` also asks for the drivers of the feature the profile implies, such as the HTTP server for `--profile http`. `nakara remove` shows only the feature list. Escape cancels the command.

When standard input or standard error is not a terminal, for example in a script or CI, each list is printed with numbers:

```text
Features to include (comma-separated numbers; empty for none):
  1. authentication
  2. cache
  ...
> 2,5
```

Empty input selects nothing in a feature list and keeps the defaults in a driver list. Passing `--with`, `--driver`, or feature names skips the lists entirely, which is the better choice for scripts.

## Dry runs and output

`add` and `remove` prepare every change in memory and write only after all checks pass, so a refused command leaves the project untouched. `--dry-run` prints the changes without writing them:

```text
$ nakara add cache --dry-run
Resolving Nakara packages...
would update .env.example
would update Cargo.toml
would create src/config/cache.rs
would update src/config/mod.rs
would update src/providers/mod.rs
nakara features: cache, database, database-http, database-sqlite, http, http-axum
```

Without `--dry-run` the same lines appear without `would`. Each change is `create`, `update`, or `delete` followed by a path, listed in path order. Notes start with `note:`, and the last line lists the enabled features. When the changes are written, `Cargo.toml` is written last.

## nakara package:add

```text
nakara package:add <crate> [--path <dir>] [--features <a,b>]
```

`package:add` runs `cargo add` for a third-party package, then wires every package it brings that declares `[package.metadata.nakara.install]`: config, provider, files, and `.env.example` lines, the same way as built-in features. The package name `nakara-mailer` in the examples is a placeholder.

```bash
nakara package:add nakara-mailer
nakara package:add nakara-mailer --path ../nakara-mailer --features smtp
```

- `--path` adds a local package directory instead of one from crates.io.
- `--features` passes features to `cargo add`.

The CLI only reads the declaration and copies the stub files it names. It never runs package code. If wiring fails, `Cargo.toml` and `Cargo.lock` are restored. See [Writing Packages](/reference/packages/).

## nakara doctor

```bash
nakara doctor
```

```text
project: /home/you/blog
nakara features: database, database-http, database-sqlite, http, http-axum
status: ok
```

Instead of `status: ok`, `doctor` prints one `problem:` line per issue:

- wiring missing for an enabled package, such as its config entry, provider entry, or `pub mod` line in `src/lib.rs`. `nakara add` with its feature restores it.
- wiring left over from a package that is not enabled. `nakara remove` with its feature removes it.
- a provider entry whose `depends_on` list does not match the enabled packages.
- a feature that another feature enables but that is not listed in `Cargo.toml`.
- a profile that no enabled package provides.

## CLI and framework versions

The CLI and the framework are versioned and released separately:

- The CLI has its own version, which comes from the git tag. Pushing `cli-v<major>.<minor>.<patch>`, or running the release workflow by hand and typing the version, makes the CLI release workflow write that version into `cli/Cargo.toml`, build the binary for every platform, and publish a GitHub release. `nakara --version` prints it. The `version` in the repository is only a placeholder. `install.sh` installs the latest CLI release, or a specific one with `NAKARA_VERSION`.
- The framework version comes from the git tag. Pushing `v<major>.<minor>.<patch>` (a pre-release suffix such as `v1.0.0-rc.1` also works) makes the release workflow write that version into every framework crate and into `FRAMEWORK_VERSION`, then publish the crates to crates.io. The `version` in the repository's `Cargo.toml` is only a placeholder. Its GitHub release is never marked latest, so `install.sh` keeps installing the CLI.
- New projects depend on the framework version the CLI was built for (`FRAMEWORK_VERSION` in `cli/src/main.rs`), not on the CLI version. A test keeps that constant equal to the workspace version in the repository. Override it with `--nakara-version`, or use `--nakara-path`.

A newer CLI can therefore create projects for the same framework version, and updating the CLI does not change existing projects. To update the framework in a project, edit the `nakara` dependency in its `Cargo.toml`.
