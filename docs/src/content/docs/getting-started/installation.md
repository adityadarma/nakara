---
title: Installation
description: Install the nakara CLI and choose where new projects take the framework from.
---

To use Nakara you need a Rust toolchain and the `nakara` CLI. New projects take the framework from crates.io.

## Requirements

- **Rust.** The workspace sets `rust-version = "1.100"` in `[workspace.package]` of the root `Cargo.toml`, and new projects use `edition = "2024"`. Install Rust with [rustup](https://rustup.rs) and keep it on the stable channel.
- **Cargo network access.** The CLI calls `cargo metadata` to read package declarations, so the first `nakara new` downloads the framework and its dependencies.
- **Database servers, only if you use them.** SQLite needs nothing extra. PostgreSQL, MySQL, MariaDB, and Redis must be running and reachable when you choose those drivers.

## Install the CLI

### Prebuilt binary

The install script downloads the latest CLI release from GitHub, checks its SHA-256 checksum, and installs the `nakara` binary:

```bash
curl -fsSL https://adityadarma.github.io/nakara/install.sh | bash
nakara --version
```

Prebuilt binaries exist for:

| OS | CPU | Target |
| --- | --- | --- |
| Linux | x86_64, aarch64 | `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` |
| macOS | x86_64, Apple Silicon | `x86_64-apple-darwin`, `aarch64-apple-darwin` |
| Windows (Git Bash, MSYS2, Cygwin) | x86_64 | `x86_64-pc-windows-msvc` |

The script needs `curl` or `wget`, `sha256sum` or `shasum`, and `tar`. If the checksum does not match, it stops and installs nothing.

The script reads these environment variables:

| Variable | Default | Purpose |
| --- | --- | --- |
| `NAKARA_VERSION` | `latest` | CLI version to install. `0.1.0`, `v0.1.0`, and `cli-v0.1.0` all mean the release tagged `cli-v0.1.0`. |
| `NAKARA_INSTALL_DIR` | `${CARGO_HOME:-$HOME/.cargo}/bin` | Directory for the binary |
| `NAKARA_REPO` | `adityadarma/nakara` | GitHub repository as `owner/name` |
| `NAKARA_DOWNLOAD_URL` | `https://github.com/$NAKARA_REPO/releases` | Base URL of the releases |

Pass a variable to `bash` to apply it:

```bash
curl -fsSL https://adityadarma.github.io/nakara/install.sh \
  | NAKARA_VERSION=0.1.0 NAKARA_INSTALL_DIR=~/bin bash
```

If the install directory is not on your `PATH`, the script prints a note. Add the directory to your shell profile to run `nakara`.

### With Cargo

The crate is `nakara-cli`, and the binary it installs is `nakara`:

```bash
cargo install nakara-cli
```

To build from a checkout of the repository, run this in the repository root:

```bash
cargo install --path cli
```

## Choose the framework source

`nakara new` writes the `nakara` dependency into the new project's `Cargo.toml`. Flags choose where it comes from:

| Flag | Written to `Cargo.toml` |
| --- | --- |
| none | `version = "0.1.0"`, the version this CLI was built for |
| `--nakara-version <version>` | `version = "<version>"` |
| `--nakara-path <dir>` | `path = "<absolute dir>"` |

To work against a checkout of the framework, point at the repository root, the directory that holds the facade `Cargo.toml`:

```bash
nakara new blog --profile http --with database --driver database=sqlite \
  --nakara-path /path/to/nakara
```

The CLI resolves `--nakara-path` to an absolute path and fails if the directory does not exist. `--nakara-path` cannot be combined with `--nakara-version`.

## CLI and framework versions

The CLI and the framework have separate version numbers. `nakara --version` prints the CLI name and version, for example `nakara 0.1.6`. New projects depend on the framework version that the CLI was built for, `0.1.0` at the moment, unless you pass a source flag. See [The nakara CLI](/getting-started/cli/#cli-and-framework-versions) for how the two are released.

## Next steps

Create an application in [Your First Project](/getting-started/first-project/).
