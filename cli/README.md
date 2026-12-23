# nakara-cli

Project manager for Nakara applications. It installs the `nakara` binary.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust.

## Install

```bash
curl -fsSL https://adityadarma.github.io/nakara/install.sh | bash
nakara --version
```

or with Cargo:

```bash
cargo install nakara-cli
```

or build it from a checkout of the repository with `cargo install --path cli`.

## Commands

| Command | Purpose |
| --- | --- |
| `nakara new <name>` | Create an application with a profile (`http`, `worker`, `scheduler`, `console`), features, and drivers |
| `nakara add [features]` | Enable features and write their config, provider, and `.env.example` lines |
| `nakara remove [features]` | Undo `add` |
| `nakara package:add <crate>` | Wire a third-party package that declares `[package.metadata.nakara.install]` |
| `nakara doctor` | Show enabled features and missing or leftover wiring |
| `nakara about` | Print the name of the CLI |

Every command that writes files accepts `--dry-run`. The CLI manages projects only. Generators such as `make:controller` and `migrate` are commands of the application itself: run them with `cargo run -- <command>`.

## Documentation

- [Installation](https://adityadarma.github.io/nakara/getting-started/installation/)
- [The nakara CLI](https://adityadarma.github.io/nakara/getting-started/cli/)
- [Your First Project](https://adityadarma.github.io/nakara/getting-started/first-project/)
- [Writing Packages](https://adityadarma.github.io/nakara/reference/packages/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
