# Architecture notes

This is the active architecture contract. The implementation backlog and acceptance criteria live in [`tasks.md`](tasks.md).

## Documentation authority

1. `docs/architecture.md` — current architecture and design constraints. `docs/authentication.md` is the design contract of the authentication overhaul.
2. Public Rust API docs, `README.md` (overview), and `docs/guide.md` (detailed usage) — current developer/user contract.
3. `docs/tasks.md` — active prioritized implementation roadmap.
4. `docs/archive/nakara-prd-architecture-v0.1.md` — historical exploration only; never an implementation contract.

When documents disagree, the earlier item in this list wins. Historical documents must not be used to infer current crate names or behavior.

## Modularity rule

Every framework crate is a module the application can use, replace, or leave out. An application may be an HTTP server, queue worker, scheduler, console-only process, or any mix. Rules:

1. **Only `nakara-core` is shared.** It holds the lifecycle, config, container, modules, and the `ConsoleKernel`, so every kind of process needs it and nothing else. `nakara-http` is a transport module like any other: a crate depends on it only when it exists to serve HTTP requests (`nakara-session`, `nakara-authentication`, `nakara-validation`). Crates usable outside HTTP (`nakara-database`, `nakara-queue`, `nakara-cache`, `nakara-hash`, `nakara-authorization`, `nakara-schedule`, `nakara-storage`) depend on `nakara-core` only, so a worker-only application compiles without Axum. Feature crates never depend on each other: `nakara-session` does not depend on `nakara-database`, `nakara-authentication` does not depend on `nakara-database`, `nakara-hash`, or `nakara-authorization`, and so on.
2. **Contracts plus built-in drivers.** A crate that needs storage or another service defines a trait for it (`SessionStore`, `CredentialStore`, `UserProvider`, `Cache`, `HashDriver`) and ships the usual drivers itself. A built-in driver that needs another framework crate or an external library (the session `database` driver needs `nakara-database`, the `redis` driver needs `redis`) sits behind a feature of that crate, so applications that do not select it do not compile the dependency.
3. **Integrations live in the application.** Backends the framework does not ship (DynamoDB, Redis for sessions, an external API) are integrations: the application implements the framework trait and registers it through an `extend` hook. Integration settings are typed application config values loaded under `src/config/`; `DriverContext`/`StoreContext`/`ConnectionContext::app_config<T>()` supplies them to factories, so factories never read environment variables. The example lives in `examples/full/src/integrations/` (`dynamodb_session.rs`, a `SessionStore` on Amazon DynamoDB, behind the app's `dynamodb` feature). No framework crate depends on such a library.
4. **Optional coupling is a Cargo feature.** When a crate offers a part built on another framework crate, that part sits behind a feature of the crate (for example `nakara-authentication/session` for the session guard), and the facade turns it on only when the application enables both features.
5. **Each process kind has its own kernel.** `nakara-core::ConsoleKernel` runs commands and is the entry point of every application; commands declare their `ExecutionMode` (`Console`, `Worker` for `queue:work`, `Scheduler` for `schedule:*`, `Http` for `serve`). `nakara-http::HttpKernel` exists only in applications that serve HTTP and is plugged into the console kernel through `ServeCommand`. A worker-only application uses `ConsoleKernel<dyn Provider>` with plain `Provider`s and never enables the `http` feature; modules declare the modes they take part in with `Provider::modes`, so HTTP-only providers (`SessionProvider`, `DatabaseAuthProvider`) are skipped in a worker.
6. **Correlation and redaction live in core.** `CorrelationId` is async task-local and crosses HTTP → queue dispatch → worker through `Envelope`; HTTP and worker spans expose it. `nakara-core::telemetry` owns the one redaction policy used by framework logs. Queue failed-job APIs are safe projections; raw backend payload remains private for exact retry.
7. **Config follows the driver.** Settings that belong to one driver live in that driver's config (`DatabaseDriverConfig::table`, `FileDriverConfig::path`, `CookieDriverConfig::key`); the top-level config only names the driver in use and holds settings shared by every driver. A driver's required values are checked only when it is the driver in use.

Allowed dependencies today (checked by `cargo tree`):

| Crate | Framework dependencies |
|---|---|
| `nakara-core`, `nakara-logging`, `nakara-cli`, `nakara-authorization` | none |
| `nakara-database`, `nakara-hash` | `nakara-core` (usable without HTTP) |
| `nakara-queue` | `nakara-core`; `redis` library (not `nakara-redis`) only with its `redis` feature |
| `nakara-schedule` | `nakara-core`; Tokio/chrono/chrono-tz; external `redis` library only with its own `redis` feature |
| `nakara-view` | `nakara-core`; `minijinja`; `nakara-http` (`default-features = false`) only with its `http` feature |
| `nakara-storage` | `nakara-core`; AWS SDK (`aws-config`, `aws-sdk-s3`) only with its own `s3` feature |
| `nakara-redis` | `nakara-core`; `redis` library |
| `nakara-cache` | `nakara-core`; `redis` library (not `nakara-redis`) only with its `redis` feature |
| `nakara-http` | `nakara-core`; `axum`, `tokio`, and `tower` only with its default `axum` feature (the server-neutral `contract` module and `HttpError` compile without it) |
| `nakara-session` | `nakara-core`, `nakara-http` (`default-features = false`; Axum only with its `axum` feature); no `nakara-database` (the `database` driver calls a `SessionDatabase` trait; `nakara-database` implements it with its `session` feature), `redis` (not `nakara-redis`) only with its `redis` feature |
| `nakara-validation` | none for plain validation; `nakara-core` and `nakara-http` with Axum only with its `axum` feature |
| `nakara-authentication` | `nakara-core`, `nakara-http` (`default-features = false`; Axum only with its `axum` feature); `nakara-session` only with its `session` feature |
| `nakara` (facade) | any, each behind a feature |

A worker-only build (`features = ["logging", "database-sqlite", "queue", "cache", "hash-argon2id"]`) contains neither `nakara-http` nor `axum`; keep it that way when adding crates. `examples/worker` is such an application (`features = ["queue", "database-sqlite", ...]`) and CI fails if it ever pulls in `axum`, `hyper`, or `nakara-http`.

## Application layout

Both examples use the same layout:

- `src/providers/mod.rs`: framework modules (`DatabaseProvider`, `RedisProvider`, `CacheProvider`, `QueueProvider`, `SessionProvider`, ...) and their driver/integration dependencies. They bind services and own no routes or business logic. `HttpKernel::providers` starts them before any route is built. Third-party providers are registered the same way.
- `src/modules/`: application feature modules, one folder each, holding the controllers listed in `modules::routes()`. They declare what they need through `Provider::dependencies`, so a feature can move to its own crate without touching `providers/mod.rs`.
- `src/kernel.rs`: joins `providers::all()` and `modules::routes()` and builds the kernels of the process kinds the application has.
- `src/config/`, `src/integrations/`, explicit `DatabaseSource`s, and explicit `JobSource`s. Packages keep their own sources in their own crates.
- `src/lib.rs` exposes the application as a library; `src/main.rs` is only the entry point.
- `tests/feature/` (the whole application through its router or console kernel), `tests/unit/` (one piece at a time), and `tests/support/` (shared helpers), next to `src/`. `src/` holds no test code: the `[lib]` and `[[bin]]` test harnesses are off.

`examples/full` serves HTTP, so its features have a provider and a `Routes`, and it has an `HttpKernel` behind `serve`. `examples/worker` never serves HTTP: plain `Provider`s, `ConsoleKernel<dyn Provider>` only, default command `queue:work`. It uses the database the same way as the app (`DatabaseProvider` opens the connection, migrations live in `src/database/migrations/`, and the module's repository uses a model and the default connection). No command checks for pending migrations; run `migrate` when deploying. `examples/scheduler` is scheduler-only: `ExecutionMode::Scheduler`, Redis coordination, manual IANA timezones, and no HTTP stack.

**Connections are shared by name, not by crate.** `nakara-database` and `nakara-redis` open connections and bind them in the container twice: the default as the unnamed instance (`DatabaseConnection`, `redis::Client`) and every connection under its name (`Container::bind_named`). Example application connections are role-based and independently configured (`sqlite`/`pgsql`/`mysql`/`mariadb` databases; `default`/`cache` Redis), each with its own env prefix, driver/server, credentials, and database number. A store that needs a connection asks the container for the library type by name, so feature crates remain independent. Primary manager lookup APIs use `connection(name)`/`store(name) -> Result<_, NamedResourceError>` (`NotDefined`/`Unavailable`); optional low-level lookup consistently uses `get(name) -> Option<_>`. An application can bind its own clients. Framework modules that also run outside HTTP implement only `Provider`; `HttpKernel::providers` adapts them internally for an HTTP process.

## Crates
- `nakara-core`: application lifecycle, builder, shared errors/result, and the container (one instance per type, plus named instances per type). A module can register a `TaskScope` in the container while it initializes; the HTTP kernel, queue worker, scheduler, and console kernel run each request, job, task, or command through `Container::scoped`, which enters every registered scope. The database module uses this to bind each task to its application's default connection.
- `nakara-http`: server-neutral contract (request, response, headers, extractor traits), `HttpError`, router, middleware, controller dispatch, request context, and `HttpKernel`, all compiled without a web server. `HttpKernel` hands one `HttpService` to an `HttpServerAdapter`; the built-in `AxumAdapter` is the only code that uses Axum and sits behind the default `axum` feature. The facade `http` feature enables it.
- `nakara-session`: HTTP sessions from `SessionConfig` (driver in use, per-driver settings, lifetime, cookie). Built-in drivers live one per file in `src/driver/` (`database` through a `SessionDatabase` bound in the container, `redis`, `file`, `array` (in-process), and `cookie`, which encrypts the session into the cookie). Other stores implement `SessionStore` in the application and are registered with `SessionProvider::extend(kind, factory)`. `SessionProvider` binds the `SessionManager`; the `start` middleware loads and saves the `Session` around each request, and `verify_csrf` checks the CSRF token, sent in the `X-CSRF-Token` header or, for plain HTML forms, in a hidden `_token` field of an `application/x-www-form-urlencoded` body (the header wins). `nakara-http` provides the `Form<T>` extractor for such bodies.
- `nakara-authentication`: guard-based authentication with `token`, `session`, and `basic` drivers built from `AuthConfig`. Users come from the application's `UserProvider` and tokens from its `CredentialStore`, so it needs no database or hash crate. The `session` driver (feature `session`, default on) keeps the user id in `nakara-session`'s `Session`. `#[derive(Authenticatable)]` (`nakara-authentication-macros`, re-exported by this crate) implements `Authenticatable` from an `#[auth(id)]` field, the primary key of a `Model` derived on the same struct, or a field named `id`; it does not depend on `nakara-database`.
- `nakara-hash`: configurable Argon2id, bcrypt and scrypt password hashing, verification and rehash detection; independent of auth.
- `nakara-authorization`: role/permission contracts.
- `nakara-database`: SQLx and SeaQuery for SQLite, PostgreSQL, MySQL/MariaDB. `DatabaseConfig` has a `default` connection name and named `connections`, each a `ConnectionConfig` with its own driver; `DatabaseProvider` opens `Pools` during lifecycle init, binds the default `Database` and the `Pools` registry, registers the default connection and a task scope (`TaskScopes`) so `Db` and `Model::query()` resolve without a handle, and owns the migration, seeder, and `make:*` commands. The layers inside the crate are the SQL builder (`builder/`: `Conditions`, `QueryChain`, mutation builders, `Executor`), the ORM (`orm/`: `Model`, `ModelQuery`, relations, hooks), and the derive macros (`nakara-database-macros`). Migration commands deliberately open the selected named connection directly (`--connection <name>`, default when omitted) so they can run without the application lifecycle; each connection keeps independent migration history; migration runner/schema builder lives in `migration.rs` and `migration/schema.rs`, seeder contract/runner in `seeder.rs`. Application files live in `app/src/database/migrations/` and `app/src/database/seeders/`. See `docs/database-orm-architecture.md`.
- `nakara-schedule` (ADR-0001): explicit `ScheduleSource`s, manual application/per-task IANA timezones, `schedule:run`/`work`/`list`, optional overlap and per-occurrence distributed claims. It depends only on core among framework crates; tasks may resolve application services from the container without coupling the schedule crate to them.
- `nakara-queue`: `JobHandler`, the `Queue` backend contract, and `QueueConfig` (`default` connection plus named `connections`, each with its driver); built-in `sync` (in-process) and `redis` (feature `redis`) drivers, others through `QueueProvider::extend`. `Worker` runs jobs from any backend with timeouts, backoff retries, graceful shutdown, and safe structured attempt events. `QueueStats` gives backend-neutral ready/delayed/leased/failed counts; `queue:stats` and threshold-based `queue:health` expose them. `QueueProvider` binds the `QueueManager` used by `queue:*`.
- `nakara-logging`: tracing initialization. `LOG_LEVEL` (level and per-target directives), `LOG_FORMAT` (`compact`, `pretty`, `json`), `LOG_COLOR` (`auto`, `always`, `never`); timestamps use `APP_TIMEZONE`. Each HTTP request logs one line at a level that follows the status (5xx `error`, 4xx `warn`, else `info`; `/health` and `/up` at `debug`).
- `nakara-storage`: named disks from `StorageConfig` (`default` disk plus named `disks`). The `Storage` contract requires read/write/delete/exists/metadata/list/copy/move and provides defaults for URLs (`url`, `temporary_url`, `temporary_upload_url`), visibility, streaming (`read_stream`/`write_stream` over `AsyncRead`), directories, and convenience methods; built-in drivers override them where the backend can do better (S3 presigning, multipart, `DeleteObjects`, delimiter listing). Built-in `local` (normalized relative paths, symlinks rejected, atomic writes) and `s3` (feature `s3`; prefix isolation, lazy client, explicit credentials or the AWS provider chain, S3-compatible endpoints). Others go through `StorageProvider::extend`. `StorageProvider` binds the `StorageManager` and the default disk as `Arc<dyn Storage>` in every execution mode. Errors are typed by `StorageErrorKind` and never contain bucket, endpoint, or credentials.
- `nakara-view`: MiniJinja templates. `ViewConfig` (`path`, `extension`), `ViewProvider` binds a `ViewManager` in every execution mode, so jobs and commands render too. Template names are dot-separated segments of `a-zA-Z0-9_-` (`emails.welcome` is `emails/welcome.html`), so a name cannot leave the template directory. Filters, functions, and globals are added with `ViewProvider::configure`. Errors never include context values. The `http` feature adds the `Html` response and `ViewManager::html`.
- `nakara-cache`: `Cache` contract and `CacheConfig` (`default` store plus named `stores`); built-in `array` (in-process), `file`, and `redis` (feature `redis`) stores; others through `CacheProvider::extend`. `CacheProvider` binds the `CacheManager` and the default store as `Arc<dyn Cache>`.
- `nakara-redis`: `RedisConfig` (`default` connection plus named `connections`); `RedisProvider` binds one lazy `redis::Client` per connection, unnamed for the default and by name for each.
- `nakara-validation`: validator re-export.
- `nakara`: public facade. Only `core` is always re-exported; every other crate sits behind a Cargo feature of the same name (`authentication`, `session`, and `validation` imply `http`; `full` enables all). With `session` and `database` both enabled, the session `database` driver is on.
- `nakara-cli`: separate project manager: `new`, `add`, `remove`, `package:add`, `doctor`, and `about`. Module, controller, middleware, service, and model generators are not in the CLI: `nakara-http` owns `make:module`, `make:controller`, and `make:middleware`, `nakara-core` owns `make:service` (feature `scaffold`), and `nakara-database` owns `make:model`; the application binary runs them. It owns only the application skeleton. Files a feature adds (configs, source registries, profile kernels) live in the `stubs/` directory of the crate that owns them and are declared in its `[package.metadata.nakara.install]`. The CLI reads declarations through `cargo metadata`, never runs package code, and writes explicit code above `// nakara:*:end` markers, so third-party packages are installed the same way as official crates (`docs/packages.md`). Nothing is written unless every check passes. Database/queue operational and scaffold commands are owned by their modules, not adapted through CLI.

## Application modules
- `app/src/providers/mod.rs`: framework providers and their configured dependencies; `app/src/modules/mod.rs`: the feature module list.
- `app/src/modules/todos/`: controller handles HTTP/permissions, service handles application flow, repository owns the model queries.
- `app/src/modules/auth/`: `UserService` handles password hashing/verification and rehash; `UserRepository` owns user queries. Access tokens of the `token` driver use `SqlCredentialStore` (`auth_access_tokens`) from `nakara-database`. Sessions are stored by `nakara-session` (`sessions` table with the database driver).
- `app/src/integrations/`: backends the framework does not ship, implemented against framework traits and registered in `kernel.rs` (`dynamodb_session.rs`).
- Modules register repositories and services in the container; handlers resolve services through `Inject<T>`.

## Current implementation status and roadmap

Implemented foundations:

- Core lifecycle, dependency ordering, partial-startup rollback, named container bindings, and per-command module selection.
- HTTP kernel with owned lifecycle, plain provider composition, middleware, and attribute-based controllers.
- Named database/Redis connections, session/cache/queue drivers, typed custom integration config, and independent feature flags.
- Opaque revocable access tokens are the current authentication default; session auth is an optional feature. Nakara does **not** currently use JWT or refresh tokens.
- Explicit package-owned `DatabaseSource`/`JobSource`/`ScheduleSource` composition with no build discovery or generated runtime registry.
- Scheduler process with manual IANA timezones, bounded catch-up, renewable overlap leases, and Redis per-occurrence one-server claims.

The implemented roadmap is recorded in [`tasks.md`](tasks.md); new work must be added there with its own task ID before implementation.

## Security reminders
- Never log credentials, tokens, secrets or database URLs.
- Design queue handlers to be idempotent.
- Keep transactions explicit and bounded.
