---
title: Queues
description: Background jobs with the sync, database, and redis drivers, retries with backoff, failed jobs, and the queue worker.
---

The `nakara-queue` package runs work outside the request that asked for it. Code dispatches a job by name with a JSON payload. A worker process claims the job, runs its handler with a timeout, and retries it with backoff when it fails.

## Installing

```bash
nakara new shop --with queue --driver queue=redis
# or, in an existing project
nakara add queue --driver queue=database
```

Without a `--driver`, the CLI installs the `sync` driver. The CLI writes:

- `src/config/queue.rs`, the `QueueConfig` loader;
- `src/jobs/mod.rs`, the application's job registry (`ApplicationJobs`);
- the provider entry `QueueProvider::new().source(crate::jobs::ApplicationJobs)` in `src/providers/mod.rs`;
- `QUEUE_CONNECTION` in `.env.example`.

| Driver | Kind | Facade features | Storage |
| --- | --- | --- | --- |
| `sync` | `QueueConnectionConfig::Memory` | `queue` | In-process queue. Other processes cannot see it, and a restart loses it. Use it for tests, or when the same process dispatches and works. |
| `database` | `QueueConnectionConfig::Database` | `queue`, `database` | One row per job in a table of the application database. |
| `redis` | `QueueConnectionConfig::Redis` | `queue`, `redis` | Lists and sorted sets in Redis under a namespace. |

### The worker profile

A project that only processes jobs can skip HTTP entirely:

```bash
nakara new reports --with queue --driver queue=redis
```

The `worker` profile is chosen when `queue` is on and `http` is not. It writes a console kernel whose default command is `queue:work`. Running the binary with no arguments starts the worker. The project contains no HTTP crates.

## Configuration

`src/config/queue.rs` returns a `QueueConfig` struct literal. With all three drivers it looks like this:

```rust
use std::time::Duration;

use nakara::core::{
    Setting,
    env::{self, EnvError},
};
use nakara::queue::QueueConfig;

pub fn queue() -> Result<QueueConfig, EnvError> {
    Ok(QueueConfig {
        default: env::string("QUEUE_CONNECTION").default("sync").into(),
        job_timeout: Setting::from(env::parse::<u64>("QUEUE_JOB_TIMEOUT")).map(Duration::from_secs),
        connections: [
            (
                "database".into(),
                nakara::queue::QueueConnectionConfig::Database(nakara::queue::DatabaseQueueConfig {
                    table: env::string("QUEUE_TABLE").into(),
                    ..Default::default()
                }),
            ),
            (
                "redis".into(),
                nakara::queue::QueueConnectionConfig::Redis(nakara::queue::RedisQueueConfig {
                    namespace: env::string("QUEUE_NAMESPACE").into(),
                    ..Default::default()
                }),
            ),
            ("sync".into(), nakara::queue::QueueConnectionConfig::Memory),
        ]
        .into(),
        events: env::parse("QUEUE_EVENTS").into(),
        ..Default::default()
    })
}
```

`default` must name one of `connections`. `job_timeout` and `poll_interval` apply to every connection. The config is checked at startup, and there is no fallback.

| Variable | Driver | Default | Meaning |
| --- | --- | --- | --- |
| `QUEUE_CONNECTION` | all | the driver chosen at `nakara new` | Name of the default connection. |
| `QUEUE_JOB_TIMEOUT` | all | `60` | Seconds a job may run before it is cancelled and counted as failed. |
| `QUEUE_TABLE` | `database` | `jobs` | Table name. A plain identifier. |
| `QUEUE_NAMESPACE` | `redis` | `nakara` | Prefix of the Redis keys. |

Other fields have no env variable in the generated file:

| Field | Unset means |
| --- | --- |
| `QueueConfig::poll_interval` | 500 ms between polls while the queue is empty |
| `DatabaseQueueConfig::connection` | The default database connection |
| `RedisQueueConfig::connection` | The default Redis connection (see [Redis](/digging-deeper/redis/)) |

### The database driver

Create the table with the database package's generator:

```bash
cargo run -- make:queue-table          # table `jobs`
cargo run -- make:queue-table background_jobs
cargo run -- migrate
```

The table holds the job JSON in `payload`, plus `available_at`, `lease_token`, `lease_until`, and `failed_at`. `nakara-queue` does not depend on `nakara-database`. It calls the `QueueDatabase` trait through `QueueDatabaseService` in the container, and `DatabaseProvider` binds the SQL implementation when the facade features `queue` and `database` are both on. An application with another database library binds its own `QueueDatabaseService`. Its `claim` must be atomic across workers.

## Writing jobs

Generate a job from the application root:

```bash
cargo run -- make:job send_welcome_email
```

The command writes `src/jobs/send_welcome_email.rs` and adds `send_welcome_email::SendWelcomeEmail` to the registry in `src/jobs/mod.rs`, above the `nakara:items:end` marker. Pass `--force` to overwrite an existing file. The generated handler looks like this:

```rust
use nakara::core::Container;
use nakara::queue::{JobFuture, JobHandler};

pub struct SendWelcomeEmail;

impl JobHandler for SendWelcomeEmail {
    fn name(&self) -> &'static str {
        "send_welcome_email"
    }

    fn handle<'a>(
        &'a self,
        payload: nakara::core::json::Value,
        _container: &'a Container,
    ) -> JobFuture<'a> {
        Box::pin(async move {
            let _ = payload;
            Ok(())
        })
    }
}
```

`name()` is the name you dispatch with. `handle` receives the JSON payload and the container that the providers filled while booting in worker mode, so a job resolves services with `container.resolve::<T>()`:

```rust
use nakara::mail::{MailManager, MailMessage};
use nakara::queue::JobError;

fn handle<'a>(&'a self, payload: nakara::core::json::Value, container: &'a Container) -> JobFuture<'a> {
    Box::pin(async move {
        let to = payload["email"]
            .as_str()
            .ok_or_else(|| JobError::new("invalid_payload", "email is missing"))?;
        let mail = container.resolve::<MailManager>().map_err(|error| {
            JobError::new("mail_unavailable", "mail is not configured").with_source(error)
        })?;
        let message = MailMessage::new("Team <team@example.com>", to, "Welcome")
            .text("Thanks for signing up.");
        mail.default_mailer()
            .send(&message)
            .await
            .map_err(|error| JobError::new("mail_failed", "welcome email failed").with_source(error))?;
        Ok(())
    })
}
```

The registry is a single list. The `nakara::queue::jobs!` macro expands each entry to `mod <module>;` and builds `pub fn all()`:

```rust
nakara::queue::jobs![
    send_welcome_email::SendWelcomeEmail,
    // nakara:items:end
];
```

The job directory defaults to `src/jobs`. Change it with `jobs = "..."` under `[package.metadata.nakara.queue]` in the application's `Cargo.toml`. A package can ship its own jobs: it implements `JobSource`, and the application adds it with another `.source(..)` call on `QueueProvider`.

### Job errors

A handler returns `Result<(), JobError>`. Create one with `JobError::new(code, message)`:

- `code` is normalized to lowercase `a-z`, `0-9`, `_`, `-`, `.` and at most 64 characters;
- `message` must be safe to show an operator. It is kept to 256 characters.

Only the code and message are stored, logged, and shown by `queue:failed`. Attach the underlying error with `.with_source(error)` for your own telemetry. An `anyhow::Error` converts into `JobError` with code `job_failed` and message `job failed`, so `?` works, but the original text is not kept on the safe surface.

## Dispatching

`QueueProvider` binds `QueueManager` in every execution mode, so HTTP handlers, commands, scheduled tasks, and jobs can dispatch. `dispatch(name, &payload, max_attempts)` pushes to the default connection and returns the job ID:

```rust
use nakara::http::{HttpError, HttpResult, Inject};
use nakara::queue::QueueManager;
use nakara::core::json::json;

async fn register(Inject(queue): Inject<QueueManager>) -> HttpResult<&'static str> {
    queue
        .dispatch("send_welcome_email", &json!({ "email": "ada@example.com" }), 3)
        .await
        .map_err(HttpError::internal)?;
    Ok("queued")
}
```

The payload is any `Serialize` value. `max_attempts` counts the first run, and a value of `0` is raised to `1`. To push to another connection, use the free function with a named connection:

```rust
let redis = queue.connection("redis")?;
nakara::queue::dispatch(redis.as_ref(), "send_welcome_email", &payload, 5).await?;
```

Every job carries the current `CorrelationId`, or a new one when there is none. A job dispatched while handling a request or a scheduled task keeps that ID, and the worker logs under it.

## Running workers

```bash
cargo run -- queue:work          # default connection, until SIGINT or SIGTERM
cargo run -- queue:work redis    # a named connection
```

`queue:work` runs in `ExecutionMode::Worker`. On SIGINT or SIGTERM it stops claiming new jobs, lets the running job finish, and exits. Run as many workers as you need against `database` or `redis`. A `sync` worker only sees jobs pushed in its own process.

### Delivery rules

- **Leases.** A worker claims a job for `QUEUE_JOB_TIMEOUT` plus 30 seconds. No other worker receives it during the lease. If the worker dies, the lease expires and the job becomes ready again.
- **Timeout.** A handler that runs longer than `QUEUE_JOB_TIMEOUT` is cancelled and the attempt fails with code `job_timed_out`. A panic fails only that attempt.
- **Retries and backoff.** A failed attempt runs again after 2, 4, 8, and so on up to 256 seconds, until `max_attempts` is reached.
- **Failed jobs.** After the last attempt the job moves to the failed list with its last error. A job with no registered handler fails with code `handler_not_found`.
- **At least once.** A job can run more than once, after a retry or an expired lease. Make handlers idempotent and use transactions for side effects that need them.

### Logging

Each attempt logs one event with target `nakara_queue::job` and the fields `correlation_id`, `connection`, `job`, `id`, `attempt`, `max_attempts`, `duration_ms`, and `outcome`:

| Outcome | Level | Extra fields |
| --- | --- | --- |
| `completed` | info | |
| `retrying` | warn | `retry_in_ms`, `error_code`, `error_message` |
| `failed` | error | `error_code`, `error_message` |

`lease_lost` (warn) follows when the lease expired before the outcome was stored. `unreadable` (warn) is logged when a stored entry is not a job, and that entry moves to the failed list. Events never contain payloads or error sources. With the [logging](/basics/logging/) package installed, set the level with `LOG_LEVEL=info,nakara_queue::job=info`.

## Failed jobs

```bash
cargo run -- queue:failed        # list failed jobs, newest first
cargo run -- queue:retry <id>    # move one failed job back to the queue
cargo run -- queue:retry all     # move every readable failed job back
```

Both commands use the default connection. A retried job starts again with a fresh attempt count. `queue:failed` shows payloads with secret-looking fields redacted. An entry that cannot be read as a job shows only its size in bytes.

## Monitoring

`queue:stats` prints the job counts of one connection, or of every connection with `all`:

```bash
cargo run -- queue:stats
cargo run -- queue:stats redis
cargo run -- queue:stats all
```

| Count | Meaning |
| --- | --- |
| `ready` | Can be claimed now, including retries whose time has come and jobs whose lease expired. |
| `delayed` | Waiting for a retry backoff. |
| `leased` | Held by a worker whose lease has not expired. |
| `failed` | In the failed list. |

The counts have the same meaning for every driver. In code, `QueueManager::stats(Some("redis"))` returns a `QueueStats` with the same four fields. A `sync` connection only reports the state of the process that asks, so `queue:stats sync` run as a command always sees an empty queue. Use `database` or `redis` for monitoring across processes.

`queue:health` checks that the backend answers, and optionally checks limits:

```bash
cargo run -- queue:health
cargo run -- queue:health all --max-ready 100 --max-failed 0
```

The command exits with status 0 when every checked connection is healthy and 1 otherwise. The limits are `--max-ready`, `--max-delayed`, `--max-leased`, and `--max-failed`, each a non-negative whole number. Without limits it only proves that the counts can be read. It suits cron jobs, Kubernetes exec probes, and systemd checks.

## Custom backends

Implement the `Queue` trait (`push`, `claim`, `finish`, `failed`, `retry`, and optionally `prepare` and `stats`) and register a factory for its kind:

```rust
// src/providers/mod.rs
QueueProvider::new()
    .source(crate::jobs::ApplicationJobs)
    .extend("sqs", |ctx| Ok(Arc::new(SqsQueue::new(ctx.name())) as Arc<dyn Queue>))

// src/config/queue.rs
("sqs".into(), QueueConnectionConfig::Custom("sqs".into())),
```

The kind must differ from `sync`, `redis`, and `database`. The same `Worker` handles timeouts, retries, backoff, and shutdown for every backend. A backend that cannot count jobs keeps the default `stats`, which fails with `nakara::queue::Unsupported`.
