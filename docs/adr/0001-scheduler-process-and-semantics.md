# ADR-0001: Scheduler process and semantics

**Status:** Accepted  
**Task:** SCHED-001

## Context

Nakara needs scheduled application work without making an application an HTTP server and without coupling framework crates. A scheduled task may use any service the application composes (database, cache, queue, or its own module), but `nakara-schedule` itself may depend only on `nakara-core`. There is no build discovery: applications and packages register schedule sources explicitly.

Production deployments may run several scheduler processes. The design must state what one occurrence means, how duplicate launches and overlapping runs are prevented, what happens across DST and downtime, and how shutdown behaves. A scheduler cannot promise exactly-once side effects; tasks remain responsible for idempotency and transactions.

## Decision

### 1. Crate, module, and explicit sources

Create `nakara-schedule`, depending on `nakara-core` only among framework crates. It must not depend on `nakara-http`, `nakara-database`, `nakara-redis`, `nakara-queue`, `nakara-cache`, session, authentication, or any application crate. No existing framework crate depends on `nakara-schedule`; the facade exposes it only behind the opt-in `schedule` feature.

External libraries such as Tokio, a cron parser, and `chrono`/`chrono-tz` are direct dependencies of this crate. A Redis lock store is behind `nakara-schedule/redis` and depends on the external `redis` library only, never `nakara-redis`. A future SQL store may be behind a feature and depend directly on SeaORM, never `nakara-database`.

The application registers definitions explicitly:

```rust
pub trait ScheduleSource: Send + Sync + 'static {
    fn schedules(&self) -> Vec<Schedule>;
}

ScheduleProvider::new()
    .source(ApplicationSchedules)
    .store("redis", RedisScheduleStore::factory)
```

`ScheduleProvider` validates unique task names, expressions, timezones, lock requirements, and store capabilities before a command starts. Packages can contribute another `ScheduleSource`; the application composes each source in `providers/mod.rs`. There is no `build.rs`, inventory, linker registration, or source scanning.

A task receives a read-only context:

```rust
pub struct ScheduleContext<'a> {
    pub container: &'a Container,
    pub task: &'static str,
    pub scheduled_at: DateTime<Utc>,
    pub started_at: DateTime<Utc>,
    pub correlation_id: CorrelationId,
}
```

The task contract returns an async result. It resolves application services from the container. It can dispatch a queue job if the application includes `nakara-queue`; the schedule crate never imports that crate.

### 2. Expressions, timezone, and occurrence identity

The public cron format is the conventional five fields:

```text
minute hour day-of-month month day-of-week
```

Precision is one minute. Helper builders (`every_minute`, `hourly`, `daily_at`) compile to the same expression.

Timezone is manually configurable at two levels:

```rust
// src/config/schedule.rs: application default
ScheduleConfig::new().timezone("Asia/Jakarta")

// one task: overrides the application default
Schedule::new(CleanupReports)
    .daily_at("02:30")
    .timezone("Asia/Makassar")
```

The application timezone is `ApplicationConfig::timezone` (`APP_TIMEZONE`), shared by every execution mode. `ScheduleConfig` has no timezone of its own; `nakara-schedule` itself never reads environment variables. Every timezone is an IANA name parsed by `chrono-tz` (`UTC`, `Asia/Jakarta`, `Europe/Berlin`, and so on). A task without `.timezone(..)` inherits the application timezone; when that is unset it is UTC. Invalid timezone names and expressions fail startup before a task runs. The resolved timezone is shown by `schedule:list` and included in task telemetry.

The engine iterates UTC minute instants and tests their local representation against the expression. Therefore:

- during spring-forward, a local time that does not exist does not run;
- during fall-back, a repeated local minute runs twice because the two UTC instants are distinct;
- users who need one unambiguous daily occurrence should schedule in UTC or make the task idempotent.

An occurrence ID is `(task name, scheduled UTC minute)`. It does not use local wall-clock text, so both fall-back occurrences remain distinguishable.

Every occurrence gets a fresh UUID v4 `CorrelationId`. Task telemetry and queue jobs dispatched inside it inherit that ID.

### 3. Process and commands

Add `ExecutionMode::Scheduler`. Modules participate in it by default, like Console and Worker; HTTP-only modules remain excluded.

`ScheduleProvider` provides:

- `schedule:run [--at <RFC3339>]`: evaluate one UTC minute (current minute by default), launch every due task, wait for them, then exit nonzero if any task fails. `--at` is for operations/tests and is rejected unless it is minute-aligned.
- `schedule:work`: a long-running process. It sleeps until a minute boundary, evaluates due tasks, and launches different tasks concurrently. It keeps running after individual task errors.
- `schedule:list`: print task name, expression, timezone, and policies without running tasks.

`run` and `work` use `ExecutionMode::Scheduler` and `ProviderSelection::All`, because any registered scheduled task may resolve any Scheduler-active application module. They do not start HTTP-only modules and do not pull HTTP crates into a scheduler-only application.

### 4. Overlap policy

The default is `Allow`: a new occurrence may start while the previous occurrence of the same task is running, matching common cron behavior.

`without_overlapping()` acquires a lease named by the task before starting it. The lease has an owner token, is renewed while the task runs, and is released after success/failure. A process crash stops renewal; the backend TTL eventually frees it. Release and renewal must compare the owner token, so an expired process cannot release a newer process's lease.

If the overlap lease is held, the occurrence is skipped and a structured `overlap_skipped` event is emitted. It is not retried automatically.

A task may specify a maximum runtime. The runner cancels the task after that duration, emits `timed_out`, and releases the lease. Tasks must treat cancellation as possible and keep side effects transactional/idempotent.

### 5. One-server execution (leader per occurrence)

`on_one_server()` does not elect one permanent global leader. Every scheduler process evaluates the same tick and competes for an atomic occurrence claim keyed by task name plus scheduled UTC minute. One process wins and launches it; the others emit `not_leader` and skip it.

The claim is retained with a TTL longer than the maximum catch-up window and is not released after the task. This prevents another process (or a repeated `schedule:run`) from launching the same occurrence after the winner finishes. This is **at-most-one launch**, not exactly-once completion: if the winner dies after claiming, another process does not rerun that occurrence automatically.

Per-occurrence claims are chosen over a global leader lease because there is no idle leader, failover is immediate at the next occurrence, and unrelated task definitions do not share one failure domain.

`on_one_server()` requires a store that reports distributed capability. Startup fails if only the in-process store is configured.

### 6. Store contract and drivers

A backend-neutral `ScheduleStore` supports two atomic operations:

```rust
claim_occurrence(key, owner, ttl) -> bool
acquire_lease(key, owner, ttl) -> bool
renew_lease(key, owner, ttl) -> bool
release_lease(key, owner) -> bool
```

Built-in initial stores:

- `array`: process-local, suitable for tests and a single scheduler process; overlap only, never `on_one_server`;
- `redis` behind an `nakara-schedule/redis` feature, using the external `redis` crate and a named `redis::Client` from the container. It does not depend on `nakara-redis`. `SET NX PX` claims/leases; Lua scripts renew/release only for the matching owner token.

Other stores are application/package integrations registered through `ScheduleProvider::extend`, with typed configuration read through `ScheduleStoreContext::app_config<T>()`. An integration may resolve a library client from the container by name, but the scheduler contract never imports the framework crate that placed it there. For example, the Redis store resolves `redis::Client`; an application may bind that client itself or compose `RedisProvider`, while `nakara-schedule` knows neither path.

Keys use a configurable namespace and a hash of the task name; telemetry records the task name but never credentials, connection URLs, or backend keys containing deployment details.

### 7. Missed runs and clock behavior

Default missed-run policy is `Skip`: on startup, both commands evaluate only the requested/current minute. Scheduler downtime does not replay historical work.

A task may opt into `catch_up(max_age)`. `schedule:work` remembers the last evaluated UTC minute in memory and, after a process stall/suspend, evaluates missed minutes oldest-first up to `max_age`. Catch-up is bounded; older minutes are skipped with a count event. A process restart loses this cursor, so it does not replay downtime before startup.

Persistent restart catch-up is deliberately not in the first contract. It requires a transactional cursor/claim protocol and is a separate future decision.

All processes use system UTC time. Multi-process deployments must run clock synchronization (for example NTP). The store cannot repair hosts that disagree about the current minute.

### 8. Failure, telemetry, and shutdown

Every occurrence runs in a `CorrelationId` scope and structured span. Safe fields are task, scheduled time, actual start, delay, duration, outcome, overlap/leader decision, and correlation ID. Task inputs and internal errors go through `nakara-core::telemetry` redaction and are never persisted by the scheduler.

`schedule:run` launches all due tasks and waits for all; one or more failures produce a nonzero exit after every task has settled. `schedule:work` logs task failures and continues with later ticks.

On SIGINT/SIGTERM, `schedule:work` stops evaluating new ticks, waits for in-flight tasks, releases leases, shuts the application lifecycle down in reverse order, and exits. There is no forced shutdown timeout in the first version; deployment termination grace must exceed task timeouts. A second signal may terminate the process, in which case lease TTL is the recovery mechanism.

### 9. Example and tests after approval

After this ADR is accepted:

- support a scheduler-only application (`nakara new --profile scheduler`) with only the features it explicitly uses and no `http`, `axum`, or `hyper` dependency;
- add CI checks proving `nakara-schedule` pulls in no other framework crate except `nakara-core`, and that unrelated facade feature combinations do not pull in the scheduler;
- add explicit `src/schedules/mod.rs` and `ApplicationSchedules`;
- test expression/timezone/DST with an injected clock;
- start two real OS processes against disposable Redis and prove `on_one_server` launches one process only;
- start two processes with distinct due occurrences and prove `without_overlapping` keeps at most one running and releases/recovers after normal exit and process death;
- retain the 2-CPU build limit in the example and CI.

## Rejected alternatives

### Put the scheduler in `nakara-core`

Rejected. Core owns lifecycle and composition, not cron/time/storage policy. A separate crate keeps console/HTTP/worker applications from pulling scheduler dependencies.

### Make scheduler depend on queue/database/Redis framework crates

Rejected. It would break the framework modularity rule. Applications can resolve those services in tasks, while built-in stores depend only on external libraries behind features.

### Discover schedules from source/build scripts

Rejected. It repeats the build-discovery design already removed from database and queue. Sources remain explicit.

### Dispatch every schedule through `nakara-queue`

Rejected as a mandatory process model. It would require queue in scheduler-only applications and move queue availability into the scheduler contract. An application task may explicitly dispatch when it wants queue semantics.

### One permanent leader

Rejected for the initial version. A global lease needs leader heartbeat/failover policy and makes every task depend on one process. Per-occurrence claims solve duplicate launch with a smaller failure domain.

### Automatic unbounded catch-up

Rejected. A long outage could start thousands of stale tasks and overload dependencies. Catch-up is opt-in and bounded.

### Six-field/second-level cron

Rejected initially. Minute precision matches standard cron and avoids busy second-level scheduling, sub-minute lease churn, and ambiguous `schedule:run` semantics.

## Consequences

- The scheduler provides at-most-one **launch** only when `on_one_server` uses a distributed store. It never promises exactly-once side effects.
- Without `on_one_server`, several scheduler processes each launch the occurrence. This is intentional and visible in configuration.
- Without `without_overlapping`, long tasks may overlap. This is also intentional.
- Fall-back DST can run a local time twice; spring-forward can skip it.
- Restart downtime is skipped in the first version, even for `catch_up`; only stalls during one `schedule:work` process are replayed.
- Application tasks must be idempotent, bound their runtime, and use transactions where needed.

## Review checklist

The implementation must not start until these choices are accepted or changed:

1. five-field, minute-level cron;
2. UTC default, with manual IANA timezone configuration at application and per-task levels;
3. spring-forward skipped, fall-back repeated twice;
4. overlap allowed by default, optional renewable lease;
5. per-occurrence `on_one_server`, not a permanent leader;
6. missed runs skipped by default; bounded in-process catch-up only;
7. strict modularity: only `nakara-core` is a framework dependency; array and optional external-Redis stores first;
8. shutdown waits for bounded tasks; no first-version forced grace timeout.
