---
title: Scheduling
description: Cron-style scheduled tasks with IANA timezones, overlap leases, one-server claims, and the scheduler process.
---

The `nakara-schedule` package runs application tasks on a cron schedule. You register tasks in code, choose a timezone and policies per task, and run a scheduler process. With the `redis` store, several scheduler processes can coordinate so that a task launches on one server only.

## Installing

```bash
nakara new jobs --with schedule --driver schedule=redis
# or, in an existing project
nakara add schedule
```

Without a `--driver`, the CLI installs the `array` store. The CLI writes:

- `src/config/schedule.rs`, the `ScheduleConfig` loader;
- `src/schedules/mod.rs`, the application's task list (`ApplicationSchedules`);
- the provider entry `ScheduleProvider::new().source(crate::schedules::ApplicationSchedules)` in `src/providers/mod.rs`;
- `SCHEDULE_STORE` in `.env.example`.

### The scheduler profile

A project that only runs scheduled tasks can leave HTTP out:

```bash
nakara new cron --with schedule
```

The `scheduler` profile is chosen when `schedule` is on and neither `http` nor `queue` is. It writes a console kernel whose default command is `schedule:work`. Running the binary with no arguments starts the scheduler, and the project contains no HTTP crates.

## Defining tasks

A task implements `ScheduledTask`:

```rust
// src/schedules/prune_tokens.rs
use nakara::schedule::{ScheduleContext, ScheduleFuture, ScheduledTask};

pub struct PruneTokens;

impl ScheduledTask for PruneTokens {
    fn name(&self) -> &'static str {
        "prune_tokens"
    }

    fn run<'a>(&'a self, context: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move {
            let tokens = context.resolve::<crate::tokens::TokenService>()?;
            tokens.delete_expired().await?;
            Ok(())
        })
    }
}
```

`run` returns `anyhow::Result<()>`. `ScheduleContext` has these fields:

| Field | Meaning |
| --- | --- |
| `container` | The container the providers filled in scheduler mode. `context.resolve::<T>()` is a shortcut. |
| `task` | The task name. |
| `scheduled_at` | The UTC minute this occurrence belongs to. |
| `started_at` | When the task actually started. |
| `correlation_id` | A new UUID v4 per occurrence. Queue jobs dispatched inside the task keep it. |

Register tasks in `src/schedules/mod.rs`. There is no build-time discovery, so the list is the only place a task is registered:

```rust
use std::time::Duration;

use nakara::schedule::{Schedule, ScheduleSource};

mod prune_tokens;
mod send_digest;

pub struct ApplicationSchedules;

impl ScheduleSource for ApplicationSchedules {
    fn schedules(&self) -> Vec<Schedule> {
        all()
    }
}

pub fn all() -> Vec<Schedule> {
    vec![
        Schedule::new(prune_tokens::PruneTokens)
            .hourly()
            .without_overlapping()
            .timeout(Duration::from_secs(600)),
        Schedule::new(send_digest::SendDigest)
            .daily_at("07:30")
            .timezone("Asia/Jakarta")
            .on_one_server(),
        // nakara:items:end
    ]
}
```

Task names must be unique. A package can contribute its own `ScheduleSource`, and the application adds it with another `.source(..)` call on `ScheduleProvider`.

### Schedule builder

| Method | Effect |
| --- | --- |
| `Schedule::new(task)` | Every minute, application timezone, overlap allowed, runs on every scheduler process. |
| `.cron("*/15 * * * *")` | A five-field cron expression. |
| `.every_minute()` | `* * * * *` |
| `.hourly()` | `0 * * * *` |
| `.daily_at("HH:MM")` | Every day at that local time. |
| `.timezone("Europe/Berlin")` | Overrides the application timezone for this task. |
| `.without_overlapping()` | Skips an occurrence while the previous one still runs. |
| `.on_one_server()` | Launches each occurrence on one scheduler process only. Needs a distributed store. |
| `.catch_up(max_age)` | Replays ticks missed while one `schedule:work` process was stalled, up to `max_age`. |
| `.timeout(duration)` | Cancels the task after `duration`. |

Invalid expressions, timezones, and policy combinations fail at startup, before any task runs.

## Cron expressions

Expressions have the conventional five fields, with one-minute precision:

```text
minute hour day-of-month month day-of-week
```

Each field accepts `*`, comma lists (`1,15`), inclusive ranges (`9-17`), and steps (`*/5`, `0-30/10`). Months accept `JAN` to `DEC`. Weekdays accept `SUN` to `SAT`, and both `0` and `7` mean Sunday. As in Vixie cron, when both day-of-month and day-of-week are restricted, a date is due when either one matches. All other fields must match.

```rust
Schedule::new(Report).cron("0 9 * * MON-FRI")   // 09:00 on weekdays
Schedule::new(Backup).cron("30 2 1 * *")        // 02:30 on the 1st of every month
Schedule::new(Poll).cron("*/5 * * * *")         // every five minutes
```

## Timezones

The scheduler has no timezone setting of its own. A task without `.timezone(..)` uses `ApplicationConfig::timezone`, which `src/config/app.rs` reads from `APP_TIMEZONE`. When that is unset, the timezone is UTC. Names are IANA names such as `UTC`, `Asia/Jakarta`, or `Europe/Berlin`. An unknown name fails startup.

```bash
APP_TIMEZONE=Asia/Jakarta
```

The scheduler walks UTC minutes and checks each one in the task's local time. Around daylight saving changes:

- in spring-forward, a local time that does not exist does not run;
- in fall-back, a repeated local minute runs twice, because the two UTC instants are different occurrences.

If a task must run exactly once a day across these changes, schedule it in UTC or make it idempotent.

## Overlap and one-server policies

By default a new occurrence starts even when the previous occurrence of the same task is still running, as in plain cron.

### Without overlapping

`.without_overlapping()` takes a lease named after the task before it starts. The lease has an owner token, is renewed every third of its TTL while the task runs, and is released when the task ends. If the lease is taken, the occurrence is skipped and an `overlap_skipped` event is logged. It is not retried. If the process dies, renewal stops and the TTL frees the lease.

The lease TTL is `ScheduleConfig::lease_seconds`, 60 seconds by default and at least 3.

### On one server

`.on_one_server()` does not elect a permanent leader. Each scheduler process evaluates the same minute and tries to claim the occurrence, keyed by task name and UTC minute. One process wins and launches the task. The others log `not_leader` and skip it.

The claim is kept until its TTL ends, `ScheduleConfig::occurrence_seconds` (24 hours by default, at least 60), even after the task finishes. A repeated `schedule:run` for the same minute does not launch it again. This guarantees at most one launch, not exactly-once completion: if the winning process dies, no other process reruns that occurrence.

`.on_one_server()` needs a distributed store. With the `array` store, startup fails with:

```text
task `send_digest` uses on_one_server but schedule store `array` is not distributed
```

A task that combines `.on_one_server()` with `.catch_up(..)` must use a catch-up window shorter than `occurrence_seconds`.

## Missed runs, failures, and shutdown

- **Missed runs are skipped.** Each start evaluates only the current minute. Downtime is not replayed. `.catch_up(max_age)` only covers stalls inside one running `schedule:work` process, oldest minute first, and never ticks older than `max_age`.
- **Failures stay local.** A task error, panic, or timeout fails only that occurrence. `schedule:work` keeps running.
- **Shutdown.** On SIGINT or SIGTERM, `schedule:work` stops evaluating new minutes, waits for running tasks, releases their leases, and exits. There is no forced timeout, so give the deployment a termination grace period longer than your task timeouts.
- **Clocks.** Every process uses system UTC time. Run NTP or similar on every host that runs a scheduler.

Tasks must be idempotent and use transactions for side effects that need them.

Each occurrence logs an event with target `nakara_schedule::task` and the fields `correlation_id`, `task`, `scheduled_at`, `timezone`, `delay_ms`, `duration_ms`, and `outcome` (for example `completed`, `failed`, `timed_out`, `overlap_skipped`, or `not_leader`).

## Why the scheduler works this way

- **It is its own package.** Applications that do not schedule anything do not compile it, and the scheduler does not need HTTP, a database, or a queue. A task can still use any of them through the services your application registers.
- **Tasks are listed in code.** You register them in `src/schedules/mod.rs`. Nothing scans your source files.
- **A claim per run, not a permanent leader.** With `.on_one_server()`, servers compete for each run separately. If a server goes down, another one picks up the next run, and there is no idle leader to watch.
- **Catch-up is opt-in and limited.** Replaying every missed run after a long outage could start thousands of stale tasks at once, so missed runs are skipped unless a task asks for a bounded catch-up.
- **Minute precision.** This matches standard cron and keeps `schedule:run` simple to reason about.
- **Tasks are not sent through the queue.** A scheduler-only application needs no queue. A task that wants retries can dispatch a queue job itself.

The scheduler promises that a run is launched at most once when `.on_one_server()` uses a shared store. It cannot promise that a task's side effects happen exactly once, so keep tasks idempotent.

## Commands

```bash
cargo run -- schedule:list
cargo run -- schedule:run
cargo run -- schedule:run --at 2027-01-01T00:00:00Z
cargo run -- schedule:work
```

| Command | Behavior |
| --- | --- |
| `schedule:list` | Prints each task's name, expression, resolved timezone, and policies (`without-overlap`, `one-server`, `catch-up=..s`, `timeout=..s`). Runs nothing. |
| `schedule:run [--at <RFC3339>]` | Evaluates one UTC minute (the current one by default), launches every due task, waits for all of them, and exits nonzero if any failed. `--at` must be aligned to a minute. |
| `schedule:work` | Long-running process. Sleeps until each minute boundary, launches due tasks concurrently, and runs until SIGINT or SIGTERM. |

`schedule:run` fits an external cron entry such as `* * * * * /app/bin/cron schedule:run`. `schedule:work` fits a supervised service. All three commands run in `ExecutionMode::Scheduler` and start every provider active in that mode, so tasks can use any service the application registers. HTTP-only providers do not start.

## Stores and configuration

| Store | Kind | Facade features | Coordination |
| --- | --- | --- | --- |
| `array` | `ScheduleStoreConfig::Memory` | `schedule` | One process only. Supports `without_overlapping`, not `on_one_server`. |
| `redis` | `ScheduleStoreConfig::Redis` | `schedule`, `redis` | Across processes. Claims and leases use `SET NX PX`, and Lua scripts renew and release only for the matching owner token. |

`src/config/schedule.rs` returns a `ScheduleConfig` struct literal:

```rust
use nakara::core::env::{self, EnvError};
use nakara::schedule::ScheduleConfig;

pub fn schedule() -> Result<ScheduleConfig, EnvError> {
    Ok(ScheduleConfig {
        store: env::string("SCHEDULE_STORE").default("redis").into(),
        stores: [
            ("array".into(), nakara::schedule::ScheduleStoreConfig::Memory),
            (
                "redis".into(),
                nakara::schedule::ScheduleStoreConfig::Redis(nakara::schedule::RedisScheduleStoreConfig {
                    namespace: env::string("SCHEDULE_NAMESPACE").into(),
                    ..Default::default()
                }),
            ),
        ]
        .into(),
        events: env::parse("SCHEDULE_EVENTS").into(),
        ..Default::default()
    })
}
```

| Variable | Store | Default | Meaning |
| --- | --- | --- | --- |
| `SCHEDULE_STORE` | all | the store chosen at `nakara new` | Name of the store, a key of `stores`. |
| `SCHEDULE_NAMESPACE` | `redis` | `nakara_schedule` | Prefix of the Redis keys. Printable ASCII without spaces. |
| `APP_TIMEZONE` | all | `UTC` | Default timezone of tasks (read by `src/config/app.rs`). |

Other fields:

| Field | Unset means |
| --- | --- |
| `ScheduleConfig::lease_seconds` | 60 |
| `ScheduleConfig::occurrence_seconds` | 86400 |
| `RedisScheduleStoreConfig::connection` | The default Redis connection (see [Redis](/digging-deeper/redis/)) |

Redis keys use the namespace and a hash of the task name. Events show the task name but never connection URLs, credentials, or backend keys.

### Custom stores

Implement the `ScheduleStore` trait (`distributed`, `claim_occurrence`, `acquire_lease`, `renew_lease`, `release_lease`) and register a factory for its kind. Each operation must be atomic, and renew and release must only succeed for the matching owner token. Name the kind in the config with `ScheduleStoreConfig::Custom`:

```rust
// src/providers/mod.rs
ScheduleProvider::new()
    .source(crate::schedules::ApplicationSchedules)
    .extend("postgres", |ctx| Ok(Arc::new(PgScheduleStore::new(ctx.name())) as Arc<dyn ScheduleStore>))

// src/config/schedule.rs
("postgres".into(), ScheduleStoreConfig::Custom("postgres".into())),
```

The kind must differ from `array` and `redis`. The factory receives a `ScheduleStoreContext` with `name()`, `config()`, `container()`, and `app_config::<T>()`. A store reports through `distributed()` whether separate processes coordinate through it, and only then does it allow `on_one_server`.
