# Nakara

A modular web and background-job framework for Rust. Every feature is its own crate and Cargo feature, so an application compiles only what it uses: an HTTP API, a queue worker, a scheduler, a console tool, or any mix.

> Status: in development, not production-ready, and not yet published to crates.io. The backlog is in [`docs/tasks.md`](docs/tasks.md).

## Features

| Area | Crate | Summary |
| --- | --- | --- |
| Core | `nakara-core` | Application lifecycle, modules, container, config, console commands, generators |
| HTTP | `nakara-http` | Server-neutral kernel, router, middleware; Axum or Actix Web adapter, chosen with `http-axum` or `http-actix` |
| Database | `nakara-database` | SQLx + SeaQuery for SQLite, PostgreSQL, MySQL/MariaDB; ORM-style models and relations, migrations, seeders |
| Authentication | `nakara-authentication` | `token`, `session`, and `basic` guards |
| Authorization | `nakara-authorization` | Role and permission checks |
| Session | `nakara-session` | `database`, `redis`, `file`, `array`, and encrypted `cookie` drivers, plus CSRF |
| Validation | `nakara-validation` | Request validation, multipart, database rules |
| Queue | `nakara-queue` | Jobs with retries, backoff, failed-job handling, stats and health; `sync`, `database`, and Redis drivers |
| Schedule | `nakara-schedule` | Cron scheduler with IANA timezones, overlap leases, one-server claims |
| Cache | `nakara-cache` | `array`, `file`, `database`, and Redis stores |
| Storage | `nakara-storage` | Named disks: local and S3-compatible |
| Mail | `nakara-mail` | SMTP, sendmail, log, array, and fail transports |
| View | `nakara-view` | MiniJinja templates, optional HTML responses |
| Redis | `nakara-redis` | Named Redis connections shared by cache, session, queue |
| Hash / Crypt | `nakara-hash`, `nakara-crypt` | Argon2id, bcrypt, scrypt; AES-256-GCM encryption |
| Logging | `nakara-logging` | `tracing` setup: `compact`, `pretty`, and `json` formats, one line per request |
| CLI | `nakara-cli` | Project manager (`nakara` binary) |

Applications depend on the `nakara` facade crate and pick features by name (`http`, `database-sqlite`, `queue`, `redis`, ..., or `full`). Only `nakara::core` is always present. Feature crates do not depend on each other, and a worker-only build contains no Axum or HTTP code. See [`docs/architecture.md`](docs/architecture.md).

## Quick start

Install the CLI, then create a project.

```bash
# Prebuilt binary from the latest CLI release (Linux, macOS, Windows):
curl -fsSL https://github.com/adityadarma/nakara/releases/latest/download/install.sh | bash
# A specific CLI version, or another directory:
#   NAKARA_VERSION=0.1.0 NAKARA_INSTALL_DIR=~/bin ./install.sh

# Or build from source:
#   cargo install --git https://github.com/adityadarma/nakara nakara-cli
#   cargo install --path cli        # from a checkout

nakara --version
```

Until the crates are on crates.io, take the framework from git with `--nakara-git` (add `--nakara-tag`, `--nakara-branch`, or `--nakara-rev` to pin it), or point at a local checkout with `--nakara-path`:

```bash
nakara new blog --profile http --with database --driver database=sqlite \
  --nakara-git https://github.com/adityadarma/nakara
# or, from a checkout:
#   nakara new blog ... --nakara-path /path/to/nakara
cd blog
cargo run -- migrate
cargo run -- serve
```

Or run the example application, which uses SQLite and needs no other service:

```bash
cargo run --manifest-path examples/full/Cargo.toml     # serve on http://127.0.0.1:3000/health
```

`examples/worker` is a queue worker without HTTP, and `examples/scheduler` is a scheduler without HTTP.

## CLI

The `nakara` binary manages projects. It is separate from the application and never runs application code.

| Command | Purpose |
| --- | --- |
| `nakara new <name> [--profile http\|worker\|scheduler\|console] [--with a,b] [--driver pkg=driver]` | Create a project |
| `nakara add [features]` / `nakara remove [features]` | Enable or disable features and their config, provider, registry, and `.env.example` wiring. Without arguments, an interactive list is shown. `--dry-run` previews changes |
| `nakara package:add <crate> [--path dir]` | Add a third-party package that declares install stubs ([`docs/packages.md`](docs/packages.md)) |
| `nakara doctor` | Show enabled features and missing or leftover wiring |

### Releasing the CLI

The CLI has its own version (`version` in `cli/Cargo.toml`), separate from the framework version in `[workspace.package]`. The CLI is released by hand. To ship a CLI change, bump that version (and `Cargo.lock`), merge to `main`, then run the "Release CLI" workflow (`.github/workflows/release-cli.yml`) from `main`. It builds all platforms and publishes the release `cli-v<version>`, and fails if that version is already released. `install.sh` installs the latest CLI release, or a specific one with `NAKARA_VERSION=0.1.1`.

The framework is released by pushing a tag `v<version>` that matches `[workspace.package]` (`.github/workflows/release.yml`). It creates a GitHub release that is never marked latest, so `install.sh` keeps installing the CLI.

New projects depend on the framework version in `FRAMEWORK_VERSION` (`cli/src/main.rs`), not on the CLI version. A test keeps it equal to the workspace version.

## Application commands

Everything else runs through the application binary (`cargo run -- <command>`), because each crate owns its commands.

| Owner | Commands |
| --- | --- |
| Core | `make:service`, `make:provider` |
| Database | `migrate`, `migrate:status`, `migrate:rollback`, `db:seed`, `make:model`, `make:migration`, `make:seeder`, `make:{session,cache,queue}-table` |
| HTTP | `serve`, `make:module`, `make:controller`, `make:middleware` |
| Queue | `queue:work`, `queue:failed`, `queue:retry`, `queue:stats`, `queue:health`, `make:job` |
| Schedule | `schedule:work`, `schedule:run`, `schedule:list` |
| Cache / Session | `cache:clear`, `session:prune` |

Run `cargo run -- list` to see the commands your application includes.

Generators place files inside a module or at the top level:

```bash
cd examples/full    # generators run from the application root
cargo run -- make:service --module blog --single                # modules/blog/service.rs
cargo run -- make:service PostPublisher --module blog --folder  # modules/blog/services/post_publisher.rs
cargo run -- make:service Mailer                                # src/services/mailer.rs
cargo run -- make:model post_comment --module blog              # modules/blog/models/post_comment.rs
```

Inside a module, `--single` or `--folder` is required, except for `make:model`, which always writes `models/<name>.rs`. `--force` overwrites an existing file and `--dry-run` writes nothing.

## Application layout

```text
src/
  config/       one file per config, listed once in config/mod.rs
  providers/    framework providers (database, redis, cache, queue, session, ...)
  modules/      feature modules: controller, service, model, routes
  database/     migrations/ and seeders/
  kernel.rs     joins providers and modules for each process kind
  lib.rs        library root; main.rs is only the entry point
```

Generated code is plain Rust. Registration is explicit and sits above `// nakara:*:end` markers; nothing is discovered at build time.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features
cargo test --workspace --all-features
cargo test --manifest-path examples/full/Cargo.toml
cargo test --manifest-path examples/worker/Cargo.toml
```

Redis tests read `NAKARA_TEST_REDIS_URL`. CI is in `.github/workflows/ci.yml`.

## Documentation

- [`docs/guide.md`](docs/guide.md): detailed usage guide with examples (Indonesian)
- [`docs/architecture.md`](docs/architecture.md): architecture rules and crate dependencies
- [`docs/packages.md`](docs/packages.md): install declarations for packages
- [`docs/database-orm-architecture.md`](docs/database-orm-architecture.md): database and ORM design
- [`docs/tasks.md`](docs/tasks.md): backlog and acceptance criteria

## License

MIT. See [`LICENSE`](LICENSE).
