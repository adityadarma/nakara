---
title: Events
description: Typed events for authentication, database queries, transactions, migrations, queue jobs, scheduled tasks, and HTTP requests, and how to listen to them.
---

Framework packages emit typed events your code can listen to: a login that succeeded or failed, each SQL query with its duration, a job that was retried, and so on. Events are off by default. A package delivers its events only when its config sets `events` to `true`.

## Turning events on

Each package has its own switch, read from an env variable by the config stub that `nakara add` writes:

| Variable | Package | Events |
| --- | --- | --- |
| `AUTH_EVENTS` | authentication | `AuthEvent` |
| `DB_EVENTS` | database | `DatabaseEvent` |
| `QUEUE_EVENTS` | queue | `JobEvent` |
| `SCHEDULE_EVENTS` | schedule | `ScheduleEvent` |
| `HTTP_EVENTS` | http (`ServerConfig`) | `HttpEvent` |

In a config you write by hand, call `.events(true)` or set the `events` field. An unset or `false` switch means no listener is called and no event is built.

## Listening

Register listeners on the package's provider (the authentication package uses `AuthManagerBuilder::on`):

```rust
use nakara::database::{DatabaseEvent, DatabaseProvider};

let provider = DatabaseProvider::new().listen(|event| {
    if let DatabaseEvent::QueryExecuted(query) = event {
        tracing::info!(
            sql = %query.sql,
            ms = query.duration.as_millis() as u64,
            rows = ?query.rows,
            "query"
        );
    }
});
```

`QueueProvider` and `ScheduleProvider` have the same `listen`. HTTP listeners register on the kernel with `HttpKernel::listen`, and `HttpApplication::events()` adds them later. Each manager also exposes `events()` for listeners you add later.

Listeners run synchronously in the task that caused the event. Keep them short and spawn a task for slow work. A listener that panics is logged and skipped; it never fails the operation.

Do not run a query on the same database from a `DatabaseEvent` listener. That query emits its own event, which calls the listener again. Use a separate pool, or send the event to a channel.

## What each package emits

| Event | Variants |
| --- | --- |
| `AuthEvent` | `Attempting`, `Failed`, `Lockout` (throttled, with `retry_after`), `Login`, `Authenticated`, `Logout` |
| `DatabaseEvent` | `QueryExecuted`, `TransactionBegan`, `TransactionCommitted`, `TransactionRolledBack`, `MigrationStarted`, `MigrationFinished`, `MigrationFailed` |
| `JobEvent` | `Processing`, `Processed`, `Retrying`, `Failed`, `LeaseLost`, `Unreadable` |
| `ScheduleEvent` | `Starting`, `Finished`, `Failed` (`Error`, `TimedOut`, `Panicked`, `LeaseLost`), `Skipped` (`Overlap`, `NotLeader`) |
| `HttpEvent` | `Started`, `Completed` (status and duration; also for 404 and error responses) |

`QueryExecuted` carries the connection name, driver, `Execute` or `Fetch`, the SQL text with placeholders, the bind count, the duration, the row count (`None` on failure), the error text, and whether it ran in a transaction. A transaction that is dropped without `commit` or `rollback` is rolled back by the driver and not reported.

## What events never contain

- Bind values. The SQL has `?` or `$n` placeholders.
- Job payloads and error sources. Job errors use the safe `JobError::message`.
- Headers, cookies, tokens, and bodies. `HttpEvent` carries the method, the status, the duration, the correlation ID, and the path and query with credentials redacted, like the `nakara_http::request` log line.
- Passwords. `AuthEvent::Failed` and `Lockout` carry the login identifier you passed to `attempt`, not the password.

The `nakara.database.query` log line at `debug` is unchanged and still carries no SQL text.

## Cost

With events off, the added cost per database query is one `Instant::now()` and one atomic read. In a SQLite benchmark of 30,000 queries per round, the difference from the code before events was inside the run-to-run noise (about 29 µs per query). A listener adds about 0.5 µs for the SQL copy plus whatever the listener does.
