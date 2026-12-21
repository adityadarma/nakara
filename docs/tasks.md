# Nakara framework tasks

This is the active implementation backlog. `docs/architecture.md` defines the current architecture; `docs/archive/nakara-prd-architecture-v0.1.md` is an archived historical document.

## Status and priorities

- `[ ]` not started, `[~]` in progress, `[x]` done.
- **P0** security/correctness before a stable release.
- **P1** architecture consistency and public API before a stable release.
- **P2** operations, developer experience, and production readiness.
- **P3** product features that can follow the stable core.

A task is complete only when its acceptance criteria and its own tests pass. Every code task must also keep these green:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features
cargo test --workspace --all-features
cargo test --manifest-path examples/full/Cargo.toml
cargo test --manifest-path examples/worker/Cargo.toml
```

## Phase 1: lifecycle and security correctness

### [x] LIFE-001 — Keep lifecycle ownership with an embedded HTTP router (P0)

**Problem:** `HttpKernel::into_router()` returns a router and drops `Lifecycle`, so module `shutdown()` hooks never run.

**Work:**
- Replace or supplement `into_router()` with an owning value such as `HttpApplication { router, lifecycle }`.
- Give that value an explicit async/sync shutdown API. Do not silently detach resources.
- Keep a convenient test API, but make its cleanup deterministic.
- Update app feature-test helpers to retain and shut down the runtime.

**Acceptance:**
- A test module records `boot` and `shutdown`; both `serve` and embedded-router paths call shutdown exactly once.
- Dropping or shutting down the test application does not leave tasks/resources alive.
- The public API documents who owns shutdown.

### [x] LIFE-002 — Roll back partial lifecycle startup (P0)

**Problem:** if module B fails in `init`, module A, which already initialized resources, gets no cleanup.

**Work:**
- Define the lifecycle state tracked after each successful `init`, `register`, and `boot`.
- On an `init`, `register`, or `boot` failure, clean completed modules in reverse dependency order.
- Decide whether the existing `shutdown` hook is sufficient or add a separate initialization rollback hook.
- Remove the README limitation that tells modules not to expect cleanup after `init` failure.

**Acceptance:**
- Tests cover failures in `init`, `register`, and `boot` at multiple positions.
- Already-started modules are cleaned exactly once in reverse order.
- Modules not yet started receive no cleanup call.
- The original startup error remains the returned error; cleanup errors are logged/aggregated without hiding it.

### [x] SEC-001 — Make persisted queue errors operator-safe (P0)

**Problem:** arbitrary handler errors are logged, persisted in `Envelope.last_error`, and printed by `queue:failed`; they may contain credentials, URLs, SQL, or payload data.

**Work:**
- Introduce a safe error contract, for example `JobError { code, message }`.
- Bound message length and normalize control characters.
- Persist and print only the safe representation.
- Define a redacted internal telemetry path for full causes.
- Treat failed-job payloads as sensitive and avoid printing them.

**Acceptance:**
- Tests with errors containing a password, URL credentials, newlines, and a very long string prove none leak through `last_error`, tracing fields, or `queue:failed` output.
- Existing retry and failed-job behavior is unchanged.
- Error codes/messages remain useful for operators.

### [x] SEC-002 — Decide and enforce guest CSRF semantics (P1)

**Problem:** unsafe requests without an existing session cookie bypass CSRF, so the first browser login/form POST is not protected.

**Work:**
- Record the decision: API-only authenticated-session CSRF, or browser-form CSRF including guests.
- If browser forms are supported, add a guest session/token endpoint or form-token flow and require it on the first unsafe request.
- Keep bearer-token requests free of CSRF/session creation.
- Document trusted origins and SameSite assumptions.

**Acceptance:**
- Tests cover guest login/form POST, authenticated session POST, bearer-token POST, missing token, wrong token, and token rotation after login/logout.
- The README states exactly which requests require CSRF.

## Phase 2: provider and command composition

### [x] DB-001 — Add `DatabaseProvider` (P1)

**Problem:** app and worker kernels duplicate database opening/binding while Redis, cache, queue, and session use providers/modules.

**Work:**
- Add `DatabaseProvider` to `nakara-database`.
- In `init`, load `DatabaseConfig`, call `open`, and bind `Connections`, the unnamed default `DatabaseConnection`, and named connections.
- Register it in `examples/full/src/providers/mod.rs` and `examples/worker/src/providers/mod.rs`.
- Remove duplicated database bootstrap functions from both kernels.
- Keep migration commands as a documented lightweight exception that opens the default connection directly before the application lifecycle.

**Acceptance:**
- App and worker kernels contain no database-specific opening/binding code.
- Modules can declare `database` as a dependency.
- HTTP, worker, and console module tests resolve default and named connections.
- `migrate*` still runs without booting the full application lifecycle.

### [x] CORE-001 — Let commands select required modules (P1)

**Problem:** `ExecutionMode::Console`/`Worker` starts every module active in that mode. `queue:failed` may initialize database, reports, and cache although it only needs queue.

**Work:**
- Extend `Command` with required root modules, capabilities, or an equivalent selection contract.
- Resolve transitive `Provider::dependencies()` and start only that subgraph.
- Preserve an explicit “all modules for this mode” option for application commands that need it.
- Declare dependencies for built-in commands (`queue:*`, `serve`, scheduler later).

**Acceptance:**
- `queue:failed` starts only Redis/queue (and their actual dependencies), not reports/database/cache.
- `report:list` starts reports plus its transitive database/cache dependencies.
- Missing required modules and cycles produce clear errors before any module initializes.
- Tests record the exact init/register/boot/shutdown module order per command.

### [x] CORE-002 — Standardize plain providers in HTTP applications (P1)

**Problem:** non-HTTP providers need `NoRoutes` wrappers in an HTTP module list, which adds noise and makes provider composition differ by kernel.

**Work:**
- Choose one composition model: a kernel accepts base `Provider`s plus optional HTTP route providers, or formalize a provider adapter in one central place.
- Avoid repeating `NoRoutes(RedisProvider)`, `NoRoutes(CacheProvider)`, and `NoRoutes(QueueProvider)` in applications.
- Keep non-HTTP crates independent of `nakara-http`.

**Acceptance:**
- `providers::all()` reads the same conceptually in HTTP and worker examples.
- Redis/cache/queue crates still contain no HTTP dependency.
- Route-bearing application modules remain separable by feature.

## Phase 3: config and public API consistency

### [x] CFG-001 — Demonstrate truly independent named database connections (P1)

**Problem:** example `sqlite`, `pgsql`, `mysql`, and `mariadb` connections share one `DATABASE_URL` and one set of `DB_*`, so several databases cannot be configured independently.

**Work:**
- Use connection names (`sqlite`, `pgsql`, `mysql`, `mariadb`) while keeping independent env prefixes/settings per connection.
- Keep each `ConnectionConfig` responsible for its own driver.
- Update `SESSION_CONNECTION`, docs, and tests to select role names.

**Acceptance:**
- One test config opens SQLite `main` and a separate named connection with independent settings.
- Changing reporting credentials does not affect main.
- Error messages name the connection and do not reveal secrets.

### [x] CFG-002 — Demonstrate truly independent named Redis connections (P1)

**Problem:** default/cache connections still share host/credentials unless separate URLs are supplied; the contract between logical Redis databases and independent servers is unclear.

**Work:**
- Use Redis connection names `default` and `cache`, each with independent env prefixes/settings.
- Distinguish a named connection from a logical database number.
- Update queue/cache/session examples and `.env.example`.

**Acceptance:**
- Tests build default and cache clients with different hosts/credentials/databases.
- No connection silently falls back to a different server when another connection URL is set.
- Secrets remain redacted in debug/errors.

### [x] CFG-003 — Give custom drivers typed application config (P1)

**Problem:** `Custom(String)` stores carry only the kind; the DynamoDB factory reads env itself, bypassing the data-only config convention.

**Work:**
- Let driver factories access application `Config`, or define another typed extension-config mechanism.
- Move DynamoDB table/region/endpoint parsing into a `DynamoDbSessionConfig` loader under `examples/full/src/config/`.
- Apply the same mechanism to custom session, cache, and queue drivers.
- Factories must construct services only; they must not read environment variables.

**Acceptance:**
- No integration factory calls `std::env` or `nakara_core::env`.
- Invalid custom config is reported with the config type and field, without constructing the driver.
- A custom-driver test proves typed config reaches its factory.

### [x] API-001 — Standardize named resource lookup (P1)

**Problem:** database/queue lookups return `Result`, while cache/Redis return `Option`.

**Work:**
- Define a shared typed error or consistent per-manager error for `not defined`, `not open`, and `backend unavailable`.
- Make primary APIs consistent: `connection/store(name) -> Result<Arc<_>, _>`.
- Optionally retain `get(name) -> Option<_>` as an explicitly low-level lookup.
- Align container named-resolution errors with manager errors.

**Acceptance:**
- Database, Redis, cache, and queue expose the same lookup semantics and naming.
- Tests cover unknown, configured-but-unavailable, and available names.
- README examples use only the primary API.

### [x] CLI-001 — Move domain commands out of the standalone CLI (P1)

**Completed:**
- `nakara-database` owns `make:migration`, `make:seeder`, `make:model`, `migrate*`, and `db:seed` through `DatabaseProvider::commands()`.
- `nakara-queue` owns `make:job` and `queue:*` through `QueueProvider::commands()`.
- Domain scaffold implementations live in their respective runtime crates behind the default `scaffold` feature.
- Standalone `nakara-cli` contains only project-level/generic commands (`about`, module/controller/service generation); all `run_example` adapters and duplicated domain command variants were removed.
- Domain generators update explicit source registries and support optional Cargo metadata paths.

**Acceptance:**
- `app list`/`worker list` expose domain commands only when the corresponding module/source is composed.
- `nakara --help` contains no serve/database/queue/domain-generator proxy.
- Database/queue compile and test with `--no-default-features` (without scaffold commands).

### [x] CLI-002 — Manage projects and framework features from the CLI (P2)

**Completed:**
- `nakara new <name> --profile http|worker|console --with <features>` creates a project with facade features, `src/{main,lib,kernel,providers}.rs`, `src/config/`, `src/modules/`, source registries, `.env.example`, and `.gitignore`.
- `nakara add` and `nakara remove` edit the Cargo features and the wiring each feature owns: `src/config/<name>.rs` and its `configs!` entry in `config/mod.rs`, the import and entry in `providers/mod.rs`, `pub mod database;`/`pub mod jobs;` in `lib.rs`, the source registries, and `.env.example` keys. Lines go above the `// nakara:*:end` markers; providers keep a fixed order (database, redis, cache, queue, session).
- `new` and `add` share one code path, so `new --with X` and `new` followed by `add X` produce the same files.
- Changes are prepared in memory and written only after every check passes. `--dry-run` lists them. `remove` refuses `logging`, refuses `http` while session/authentication/validation or `HttpKernel` remain, and refuses when a hand-edited line still uses the feature.
- `remove` deletes generated files only while they equal their template; edited files (for example a migration registry with migrations) are kept with a note. It reports other files under `src/` that still use `nakara::<feature>`.
- Naming an enabled feature in `add` restores missing wiring. `doctor` reports wiring that is missing for an enabled feature or left over from a disabled one.
- `package:add` runs `cargo add` only and never executes installer code.

**Acceptance:**
- Unit tests cover the `new`/`add` equivalence, the add-then-remove round trip, dry runs, edited-file handling, guards, repair, and usage notes.
- A generated HTTP project with every integration passes `cargo fmt --check`, builds without warnings, runs `migrate`, `make:migration`, `make:job`, and `serve`, and builds again after `remove database queue` and a re-`add`.
- Generated worker and console projects build without HTTP crates.
- CI job `cli-generated-projects` generates HTTP, worker, and console projects, checks `cargo fmt`, `doctor`, and a warning-free build, then removes and re-adds features.

**Not included:** interactive prompts. Third-party installation is covered by PKG-001.

### [x] CLI-003 — Move controller, service, repository, and model generators out of the CLI (P2)

**Completed:**
- `nakara-core` (feature `scaffold`, default on, no dependencies) owns `make:service`; `ConsoleKernel` registers them in every application. `nakara-http` (feature `scaffold`, default on) owns `make:module`, `make:controller`, and `make:middleware`, which `ConsoleServe::serve` registers next to `serve`. `nakara-database` owns `make:model` next to `make:migration` and `make:seeder`; both reuse the core helpers (`nakara_core::scaffold`).
- Syntax: `make:<kind> [name] [--module <module> --single|--folder] [--force] [--dry-run]`. Inside a module, `--single` writes `modules/<module>/<kind>.rs` (name optional, defaults to the module) and `--folder` writes `modules/<module>/<kinds>/<name>.rs` plus its `mod.rs` (name required); one of them is required. Without `--module` the file is `src/<kinds>/<name>.rs`, and models keep honoring `[package.metadata.nakara.database] models`. `make:model` takes `[name] [table]` and, with `--module`, always writes `modules/<module>/models/<name>.rs` (no `--single`/`--folder`).
- Declarations are inserted in alphabetical order inside the existing `mod` run, so generated code stays `cargo fmt --check` clean. Existing files are never overwritten without `--force`; `--dry-run` writes nothing.
- `nakara-cli` keeps `new`, `add`, `remove`, `package:add`, `doctor`, and `about`. `make:module` and `new --module` were removed from it: `make:module` runs in the application binary and writes only an empty `mod.rs`, so `--single` and `--folder` generators do not collide with pre-made files.
- `nakara-http-macros` (`macros/http`) provides `#[controller]` with `#[get|post|put|patch|delete|head]`, `#[middleware(expr)]`, and `#[middleware_group("name")]`; it expands to an `impl Routes`. `#[skip_middleware("name")]` (on a function or the `impl`) removes middleware named with `HttpMiddleware::named`; an unused name fails startup and global middleware cannot be skipped. `auth`, `guest`, `abilities`, `ability`, and `throttle` are named after themselves. `make:controller` always generates that style and registers the struct in `modules::routes()`; the `--macro` option and the plain-function stub were removed. `RouteModule` and `HttpKernel::route(s)` became `Routes` and `HttpKernel::route(s)`, and `AppRouter` is hidden from the docs: routes exist only as attributes. The old handler trait `Controller<Args, S>` is now `Handler`.

**Acceptance:**
- Core tests cover option parsing, `--single` and `--folder` placement, required-choice errors, unknown modules, keyword and path-escape names, `--force`, `--dry-run`, placement without a module, and declaration ordering. Database tests cover models in a module and in `src/models` (including `pub mod models;` in `lib.rs`).
- In a generated HTTP project, every generator ran through the application binary and the project built without errors.

### [x] PKG-002 — Generate provider dependencies for selective commands (P2)

**Completed:**
- Install declarations name their module (`provider.name`), and entries may contain `{depends_on}`. The CLI renders it from the present `after` packages, so generated projects get `CacheProvider::new().depends_on(&["redis"])`, `QueueProvider::new().depends_on(&["redis"])`, and `SessionProvider::new().depends_on(&["database", "redis"])` exactly when those modules are installed.
- `add`, `remove`, and `package:add` rewrite generated entries of the other packages when the set changes; hand-edited entries are kept with a note, and `remove` refuses while a hand-edited `depends_on` names a removed module. `doctor` reports stale lists, and any `add` repairs them.
- Generated `providers/mod.rs` keeps one entry per line with `#[rustfmt::skip]`; an entry split over lines is recognized by its type and never duplicated.

**Acceptance:**
- CLI tests cover rendering per installed set, add/remove round trips, stale-list detection and repair, hand-edited entries, the removal guard, and split entries.
- In a generated project with a Redis cache store, `cache:clear` removed this store's key and kept another prefix's, and `session:prune` and `queue:failed` ran with the selected subgraph.

### [x] CFG-004 — Declare the config registry once (P2)

**Completed:**
- `nakara::core::configs![module::loader, ...]` expands to `pub mod module;` and `pub fn register(builder)`, so `src/config/mod.rs` lists each config once. Attributes such as `#[cfg(feature = "dynamodb")]` apply to the module and its registration.
- The CLI skeleton, `nakara add`/`remove`, and `examples/full` and `examples/worker` use it; `add` stops with a message on a config registry in the old `mod` + `register` format.
- `src/lib.rs` keeps plain `pub mod` lines: it has no second list to keep in sync.

**Acceptance:**
- CLI tests check the generated list and its install order, idempotent `add`, and the old-format error; the examples compile with and without the `dynamodb` feature.

### [x] PKG-001 — Keep install stubs in the crates that own them (P2)

**Completed:**
- Generated files moved from `crates/cli/templates/` to each owning crate's `stubs/`: configs (database, redis, cache, queue, session, authentication), source registries (database, queue), and profile kernels (`console` in core, `http` in http, `worker` in queue). The CLI keeps only the skeleton (`crates/cli/stubs/`).
- Each crate declares its stubs in `[package.metadata.nakara.install]`: `config`, `provider`, `module`, `files`, `env`, `after`, `profile`. The CLI has no feature table; it resolves the project with `cargo metadata`, skips optional dependencies that only weak features (`nakara-database?/session`) name, and orders packages by `after` then name.
- Declarations are validated as untrusted input: stubs stay inside `stubs/` (after symlinks), generated files stay under `src/` and never replace skeleton files, inserted lines are single lines without markers, unknown keys are rejected, and conflicting or cyclic declarations fail.
- `package:add <crate> [--path <dir>]` wires third-party packages with the same declarations and restores Cargo.toml and Cargo.lock if wiring fails.
- Projects record `[package.metadata.nakara] profile`. Removing the package that provides it switches an unchanged kernel to `console` and refuses for an edited one. Feature dependents come from the facade's feature table, not a hard-coded list.
- `make:migration`, `make:seeder`, and `make:job` read `stubs/make/*.stub` and the registry stubs, so their output is rustfmt-clean and matches what `nakara add` creates.
- `docs/packages.md` documents the format for package authors.

**Acceptance:**
- CLI tests cover stub provenance, new/add equivalence, the add/remove round trip, weak features, profile switching, declaration validation, install order, and a third-party package installed with `package:add --path`, including rollback of an invalid one.
- Generated http, worker, and console projects pass `cargo fmt --check`, `doctor`, and a warning-free build. `make:*` output passes `cargo fmt --check`.

### [x] SOURCE-001 — Compose package-owned database and queue sources without build discovery (P1)

**Completed:**
- Removed `nakara-build`, `nakara-database-build`, `nakara-queue-build`, application `build.rs`, generated registries, and `nakara::discover!()`.
- `DatabaseProvider::source` composes application/package `DatabaseSource`s and owns migration/seeder commands.
- `QueueProvider::source` composes application/package `JobSource`s and owns queue commands.
- App and worker expose explicit source modules; a package can keep and register sources from its own crate.
- CLI generators create files and update explicit `mod.rs` registries. Optional Cargo metadata controls CLI output paths only.

**Acceptance:**
- Runtime database/queue crates own source aggregation and command registration.
- No build script or build-discovery crate is required.
- App, worker, and external packages can contribute sources independently.
- CLI-generated migration/seeder/job files compile without manual registry edits.

### [x] DB-002 — Add connection selection to database commands (P2)

**Work:**
- Support `migrate [--connection name]`, `migrate:status`, `migrate:rollback`, and `db:seed` on a named database connection.
- Keep the default when omitted.
- Decide whether migration history/table names are connection-specific.

**Acceptance:**
- Integration tests run migrations independently on two SQLite connections.
- Unknown/unavailable connection errors are clear and secret-safe.

## Phase 4: verification and documentation

### [x] CI-001 — Test the promised feature graph (P1)

**Problem:** CI runs all-features only; feature-off implementations and minimal consumers can regress unnoticed.

**Work:**
- Add a framework feature matrix for at least:
  - core/default;
  - queue without Redis and queue+Redis;
  - cache without Redis and cache+Redis;
  - session without database/Redis, session+database, session+Redis;
  - authentication without session and authentication+session;
  - database only, Redis only, HTTP only, full.
- Keep worker’s “no Axum/hyper/nakara-http” check.
- Add compile tests from a consumer’s perspective for key public APIs. (The `tests/consumer` crate that did this was removed later; `examples/*` and the CLI-generated projects now cover the facade from outside.)

**Acceptance:**
- `cfg(not(feature = ...))` tests execute in CI.
- Every documented minimal feature combination compiles.
- The CI matrix remains explicit enough to diagnose one broken combination.

### [x] DOC-001 — Make active architecture and roadmap agree (P1)

**Work:**
- Replace the stale JWT/refresh-token phase in `docs/architecture.md` with the current opaque-token design, or record JWT as an optional future driver.
- Link every planned item to an ID in this file.
- Remove duplicated/stale “known gap” text from README once covered here.
- Document which files are authoritative: architecture, tasks, and public API docs.

**Acceptance:**
- No active document states that current auth uses JWT.
- README status links to this backlog instead of maintaining another list.

### [x] DOC-002 — Archive the Nakara blueprint (P2)

**Completed:**
- Renamed the historical blueprint for Nakara and moved it to `docs/archive/nakara-prd-architecture-v0.1.md`.
- Added a prominent non-authoritative notice and links to the current architecture/backlog.
- Removed the previous framework name from the repository.

**Acceptance:**
- Search results cannot mistake the Nakara blueprint for the current Nakara contract.

## Phase 5: operational readiness

### [x] DB-003 — Add production migration locking (P2)

**Completed:**
- `Migrator::up` and `Migrator::rollback` hold a per-database migration lock while they read `schema_migrations` and change the schema; the lock is released after success and after failure. `status` and `db:seed` take no lock.
- PostgreSQL uses a session advisory lock (`pg_try_advisory_lock`, key `nakara_mi`), MySQL/MariaDB `GET_LOCK('nakara_migrations:<sha1(database)>')`, SQLite an OS file lock on `<database file>.migrate.lock`; in-memory SQLite needs none. Server locks live on a dedicated connection outside the pool, so `max_connections = 1` works.
- Stale locks cannot occur: the server frees session locks when the holding connection closes, the OS frees file locks when the process exits, and dropping the lock (cancelled future) closes it.
- Waiting: `Migrator::lock_timeout` (default 300 s); `migrate` and `migrate:rollback` accept `--lock-timeout <seconds>`, `0` tries once. On timeout the command fails before touching the schema, with a backend-specific hint for finding the holder (`pg_locks`/`pg_terminate_backend`, `IS_USED_LOCK`/`KILL`, or the lock file).
- Registries are declared once with `nakara::database::migrations!`, `nakara::database::seeders!`, and `nakara::queue::jobs!` (`module::Type` per entry, expanding to `mod` lines and `pub fn all()`); generators insert one line above `nakara:items:end`, reject keyword module names, and point old-format registries to the new form.

**Acceptance:**
- Two runners on separate connections migrate concurrently on SQLite, PostgreSQL 16, and MariaDB 10.11: one applies both migrations, the other applies none. With the lock disabled the same tests fail (`table already exists` / duplicate key).
- A zero-timeout runner fails while the lock is held without changing the schema; the lock is free after a failed run and after the guard is dropped without `release`.
- CI runs the PostgreSQL and MariaDB tests through service containers (`NAKARA_TEST_POSTGRES_URL`, `NAKARA_TEST_MYSQL_URL`).

### [x] CACHE-001 — Add cache maintenance commands (P2)

**Completed:**
- `Cache` gained optional `clear()` and `prune()` (both return the number of removed entries). Their defaults fail with the typed `Unsupported { operation, reason }`, so custom stores never fake them.
- `file`: clear removes only this store's entry files (64 hex digits) and temporary files; prune removes expired or unreadable entries and temporary files abandoned for 10 minutes. Other files and other stores' directories stay.
- `redis`: clear uses `SCAN MATCH <escaped prefix>*` and `UNLINK` in batches of 500 on the store's connection database, never `FLUSHDB`; prune is `Unsupported` because Redis expires keys itself.
- `array`: clear and prune work in-process; the commands explain that a separate process cannot reach another process's memory.
- `cache:clear [store]` and `cache:prune [store]` come from `CacheProvider::commands()`, start only the `cache` module and its dependencies, and default to the default store. `CacheManager::kind(name)` reports each store's kind.

**Acceptance:**
- Memory, file, and Redis tests check clear (and prune where supported); the Redis test clears 1,200 keys in database 14 while a similar prefix there and the same prefix in database 15 keep theirs, and fails when pointed at an unreachable server, so it is not skipped silently.
- A custom store without the capabilities returns `Unsupported`; the command reports it per store, and unknown stores and extra arguments fail.

### [x] SESSION-001 — Add session garbage collection (P2)

**Completed:**
- `SessionStore::prune(before)` removes sessions with `expires_at <= before` and returns the count. The default fails with `SessionError::unsupported` (`is_unsupported()`), so custom stores never fake it. `SessionManager::prune()` and `SessionManager::kind()` expose it.
- `database`: repeated `DELETE` statements of at most `PRUNE_BATCH` (1,000) rows. SQLite/PostgreSQL use `WHERE id IN (SELECT ... LIMIT ?) AND expires_at <= ?`, MySQL/MariaDB `DELETE ... LIMIT ?`; each statement re-checks expiry, so a session renewed concurrently stays.
- `file`: streams the directory (bounded memory, yields every 1,000 entries). An expired file is renamed aside atomically, re-checked, then removed; a renewed one is restored with `hard_link`, which never replaces a newer write. Corrupt session files, temporary files abandoned for 10 minutes, and stranded set-aside files are cleaned up; other files stay.
- `redis` returns 0 (key TTLs); `array` prunes in-process; `cookie` has no server state.
- `session:prune` comes from `SessionProvider::commands()`, runs in console mode with `ProviderSelection::Only(&["session"])`, builds its own manager with the module's custom factories (the module itself is HTTP-only), and explains `depends_on` when a connection is missing. No request runs cleanup.

**Acceptance:**
- Memory, SQLite, PostgreSQL 16, and MariaDB 10.11 tests remove expired sessions across several batches and keep live ones and only those; the server tests fail when pointed at an unreachable server, so they are not skipped silently.
- File tests remove expired, corrupt, and abandoned files, keep foreign files and writes in progress, restore a session renewed during pruning, and keep every session when renewals run concurrently with a prune.
- `examples/full session:prune` removed 2,500 expired rows and kept the live one.

### [x] OBS-001 — Add queue metrics and health (P2)

**Completed:**
- Backend-neutral `Queue::stats() -> QueueStats { ready, delayed, leased, failed }`; its default returns typed `Unsupported`. `QueueManager::stats`, sorted `names`, and `kind` expose named connections.
- Semantics: due delayed jobs and expired leases count as ready even before the next claim moves them; delayed and leased count only future due/lease times. Memory computes this under one lock; Redis reads all four counts atomically with one read-only Lua script (`LLEN`/`ZCOUNT`) and never reads payloads.
- `queue:stats [connection|all]` prints counts. `queue:health [connection|all] [--max-ready N] [--max-delayed N] [--max-leased N] [--max-failed N]` checks connectivity/capability and returns a failing exit when a limit is exceeded; no limits means connectivity only. Both start only the queue provider subgraph.
- Every job attempt emits one structured event at target `nakara_queue::job`: connection/job/id, attempt/max attempts, duration milliseconds, and completed/retrying/failed outcome. Retry events include delay; failures and timeout include only operator-safe error code/message. Lease loss and unreadable entries have separate safe events. Payloads and internal sources are never recorded.

**Acceptance:**
- One shared behavioral test drives memory and real Redis through empty, ready, delayed, leased, expired-lease, and failed states; both return exactly the same snapshots.
- A tracing capture test verifies completed, retrying, terminal failure, and timeout fields and levels, and asserts that payload and source secrets never appear.
- Command tests cover parsing, named/all connections, typed unsupported stats, all threshold violations, unknown connections, and unhealthy exit. End-to-end against Redis: one ready job prints `ready=1`; `queue:health --max-ready=0` exits 1, while empty health exits 0.

### [x] OBS-002 — Add correlation/request/job IDs and redaction policy (P2)

**Completed:**
- `nakara-core::telemetry::CorrelationId`: validated 1–128-character safe IDs, UUID v4 generation, serde, and async task-local `scope/current/current_or_new`.
- `HttpKernel` always installs the outer correlation middleware. A valid `X-Request-ID` is accepted, an invalid/missing one is replaced, `CorrelationId` is inserted into request extensions and task context, and the response repeats it. Request span/events (`nakara_http::request`) record correlation/method/redacted target/status/duration, never headers or bodies.
- `Envelope` persists a correlation ID with a serde default for old entries. Dispatch takes the current ID (or creates one); retries preserve it; workers scope and instrument the handler, including their spawned panic-isolation task, so nested dispatch inherits it. Job events include the same ID.
- Central redaction covers secret-shaped names, headers, URL userinfo/fragments/query/path tokens, Bearer/Basic credentials, bounded free text, recursive JSON payload fields, and SQL parameter counts. HTTP internal logs, auth/session error Display+Debug, queue backend errors, `JobError`, worker fields, and example job logs use it. Database/Redis continue to suppress raw driver errors and SQLx parameter logging.
- `Queue::failed()` returns an operator-safe projection: readable payloads are recursively redacted and unreadable entries expose only byte count. The backend retains raw payload privately so exact retry still works; CLI never prints payload.

**Acceptance:**
- End-to-end app test sends `X-Request-ID=gateway-request_123`, dispatches from an HTTP handler, then runs a worker handler: response, request context, envelope, worker context, and event use that ID, with no scope leak afterward.
- Security tests cover Authorization/Bearer/Basic, passwords, URL credentials/query/path tokens, headers, nested JSON, SQL parameter descriptions, auth/session errors, HTTP log output, request span fields, queue event fields, and failed-job API records. Known secret strings are absent while exact retry still receives the original private payload.
- Old queue envelopes without `correlation_id` still deserialize.

## Phase 7: scheduler

### [x] SCHED-001 — Design and implement the scheduler crate and process model (P3)

**Work:**
- Create and approve [`adr/0001-scheduler-process-and-semantics.md`](adr/0001-scheduler-process-and-semantics.md) before code: schedule definitions, overlap prevention, leader election/locks, timezone/DST semantics, missed runs, and shutdown.
- Keep `nakara-schedule` dependent on `nakara-core` only; optional lock/storage implementations use external libraries behind features, never other framework modules. Support a manually configured IANA timezone as the application default and a per-task override.
- Define `schedule:run`, `schedule:work`, and how commands select scheduler modules using CORE-001.
- Add `examples/scheduler` or extend `examples/worker` only after the contract is accepted.

**Completed:**
- ADR-0001 was reviewed and accepted before implementation. `nakara-schedule` depends only on `nakara-core`; optional Redis coordination depends on the external `redis` library, not `nakara-redis`.
- Explicit `ScheduleSource`, `ScheduledTask`, `ScheduleContext`, `ScheduleProvider`, `ScheduleManager`, `ExecutionMode::Scheduler`, and `schedule:list`/`run`/`work`. Commands start all Scheduler-active application modules but no HTTP-only modules.
- Five-field minute cron supports wildcard/list/range/step and month/weekday names. `ScheduleConfig` has a manual IANA application timezone (UTC default), and every task can override it. Spring gaps skip; fall-back duplicate minutes run twice.
- Overlap is allowed by default; `without_overlapping` uses a renewable owner-token lease. `on_one_server` uses retained per-occurrence claims and requires a distributed store. Timeout/panic/error isolation, UUID v4 correlation, bounded in-process catch-up, safe telemetry, injected clocks, and graceful shutdown are implemented.
- Stores: process-local `array`; Redis with `SET NX PX` and owner-checked Lua renew/release. Custom stores use `ScheduleStore`/`ScheduleStoreContext` and typed app config without framework coupling.
- Facade feature `schedule`, Redis feature propagation, package-owned CLI stubs, `nakara new --profile scheduler`, public consumer contract, and `examples/scheduler` were added.

**Acceptance:**
- Scheduler-only example and generated scheduler profile compile without HTTP or unrelated framework crates; CI checks both dependency trees and feature combinations.
- Deterministic clock/DST/catch-up/shutdown tests pass. Real Redis tests pass.
- Two real OS processes prove one-server launches one occurrence, overlap skips the second process, normal completion releases the lease, and TTL recovers after a process is killed.

## Recommended execution order

1. SEC-001, LIFE-001, LIFE-002.
2. DB-001, CORE-001, CORE-002.
3. CFG-001, CFG-002, CFG-003, API-001, DB-002, CLI-001, SOURCE-001, CLI-002, PKG-001, CFG-004, PKG-002.
4. CI-001, DOC-001, DOC-002, SEC-002.
5. DB-003, CACHE-001, SESSION-001, OBS-001, OBS-002.
6. SCHED-001: accepted ADR, scheduler crate, scheduler-only example, and multi-process Redis verification.
7. STOR-001: modular storage crate with `local` and `s3` disks.
8. STOR-002: storage URLs, visibility, streaming, directories, and convenience methods.

## Phase 8: storage

### [x] STOR-001 — Add modular local and S3 storage disks (P2)

**Work:**
- Add `nakara-storage`, depending only on `nakara-core`, with named disks and a default disk.
- Define backend-neutral async read/write/delete/exists/copy/move/list/metadata APIs, safe typed errors, and custom driver factories with typed application config.
- Implement `local` with normalized relative paths, traversal/symlink escape rejection, atomic writes, and recursive listing that never follows symlinks.
- Implement `s3` behind `nakara-storage/s3` using the external AWS SDK directly: bucket, prefix, region, endpoint, path-style, optional explicit credentials/default AWS provider chain, pagination, and safe errors.
- Add facade features `storage` and `storage-s3`, package-owned CLI stubs, app composition, consumer contract, feature matrix, and real S3-compatible integration tests.

**Acceptance:**
- Local tests cover every operation, atomic replacement, path traversal, symlink escape, isolation between roots, and concurrent reads/writes.
- S3-compatible tests cover every operation, prefixes, pagination, metadata, missing objects, and ensure errors/logs contain no credentials.
- `nakara-storage` pulls in no framework crate except `nakara-core`; builds without S3 do not pull AWS SDK crates.

**Completed:**
- `crates/storage`: `Storage` contract, `StorageConfig`/`StorageManager`/`StorageProvider` (default disk bound as `Arc<dyn Storage>`, active in every execution mode), `StorageProvider::extend` for custom drivers with `DiskContext::app_config`, typed `StorageError`/`StorageErrorKind` with redacted messages.
- `local`: shared path normalization (`path.rs`), symlinks rejected on every component, listing never follows symlinks, atomic `.nakara-tmp-<uuid>` + rename writes.
- `s3` (feature `s3`): lazy AWS SDK client, explicit credentials or the default provider chain, validated http/https endpoint without credentials/query/fragment, path-style, prefix isolation, `list_objects_v2` pagination, encoded copy source, move as copy+delete; errors are always `Backend`/`NotFound` without SDK text; `Debug` redacts credentials.
- Facade features `storage` and `storage-s3`; package-owned `stubs/config.rs` and install metadata; `examples/full` wiring with optional `s3` feature; consumer contract; CI feature matrix; CLI roundtrip.
- Tests: local operations, atomic replacement, traversal, symlink escape, root isolation, concurrency; in-process S3 protocol mock (real signed SDK requests) for every operation, prefixes, pagination, metadata, missing objects, and secret-free errors; opt-in `live_s3_bucket_when_configured` (`NAKARA_TEST_S3_BUCKET`) against a real bucket using a random `nakara-storage-test/<uuid>/` prefix with cleanup on failure.
- Docs: README *Storage*, feature table, dependency direction; `docs/architecture.md`; `docs/packages.md`.

**Acceptance evidence:**
- Live AWS S3 (`ap-southeast-1`): every operation, unicode/space/`+` keys through copy, pagination with page size 2, metadata, `NotFound` mapping, and invalid-credential errors free of keys, secret, and bucket name; the prefix was verified empty afterwards.
- `cargo tree`: `nakara-storage --features s3` pulls only `nakara-core` among framework crates; without `s3` no `aws-*` crate.
- Generated `console` project: `nakara add storage`/`storage-s3` build with `-D warnings`; `remove storage` is refused while `storage-s3` is enabled; removing both restores a clean, building project.
- Full validation (fmt, clippy `-D warnings`, framework/app/worker/scheduler tests, 24 matrix commands, generated projects, package stubs) passes.

### [x] STOR-002 — Complete the storage API: URLs, visibility, streaming, directories (P2)

**Work:**
- URLs: `url`, `temporary_url` (presigned GET with response overrides), `temporary_upload_url` (presigned PUT returning the headers the client must send); disk-level `url` for local and S3 (CDN).
- Write options: visibility, `cache_control`, `content_disposition`, user metadata, validated against header injection; `visibility`/`set_visibility` (local permissions, S3 canned ACLs, `Unsupported` when ACLs are disabled).
- Streaming: `read_stream`/`write_stream` over `AsyncRead`; local streams into a temporary file, S3 uses bounded multipart upload with abort on failure.
- Directories and convenience: `files`, `all_files`, `directories`, `all_directories`, `make_directory`, `delete_directory`, `delete_many` (S3 `DeleteObjects`), `append`, `prepend`, `missing`, `size`, `last_modified`, `mime_type`.
- New trait methods have defaults so custom drivers keep compiling.

**Acceptance:**
- Shared directory contract passes for local, the S3 mock, a custom driver using only defaults, and a real bucket.
- Presigned URLs are followed over HTTP(S): valid, expired, and tampered requests behave correctly against real S3.
- Multipart uploads are verified on real S3 and aborted on part/source failure in the mock; local streaming never exposes partial files.
- Local-only builds still pull in no AWS crate.

**Acceptance evidence:**
- `cargo test -p nakara-storage --all-features`: 21 tests (local, S3 mock, custom-driver defaults, options, paths, config).
- Live AWS S3 (`ap-southeast-1`, random prefix, verified empty afterwards): attributes and metadata, `url` (unsigned GET refused for private objects), presigned GET with response override, expired URL refused, presigned PUT accepted and tampered headers refused, `visibility`, 11 MiB multipart upload in 3 parts read back by stream, failed source aborted, directory contract with `DeleteObjects`. The test key lacks `s3:ListBucketMultipartUploads`, so the extra leftover-upload check was skipped; the driver aborts failed uploads itself.
- Full validation (fmt, clippy `-D warnings`, framework/app/worker/scheduler tests, matrix, generated projects, package stubs) passes.
