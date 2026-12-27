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

## Application events

Framework events come from the packages. For events of your own, such as `UserRegistered` or `OrderShipped`, use `Emitter` from the `nakara-events` package. Turn it on first:

```bash
nakara add events
```

or add the `events` feature to `nakara` in `Cargo.toml`. It adds `EventProvider` to `src/providers/mod.rs`, a listener registry in `src/listeners/mod.rs`, and the `make:event` and `make:listener` commands. `nakara remove events` takes them out again. It has three parts:

| Part | What it is | Where it lives |
| --- | --- | --- |
| Event | A struct that carries the data of what happened. Any `Send + Sync + 'static` type works | `src/events/` |
| Listener | An async function that runs when that struct is emitted | `src/listeners/` |
| `Emitter` | Holds the listeners and runs them on `emit` | The container, bound by `EventProvider` |

A listener is tied to the struct it takes, not to a name. `Arc<UserRegistered>` runs only for `UserRegistered`. A typo in the type name is a compile error.

### 1. Create the event

```bash
cargo run -- make:event UserRegistered
```

This writes `src/events/user_registered.rs` and declares it in `src/events/mod.rs` and `src/lib.rs`. Add the fields that listeners need:

```rust
// src/events/user_registered.rs
#[derive(Clone, Debug)]
pub struct UserRegistered {
    pub id: u64,
    pub email: String,
}
```

Put an id, not the whole record, when listeners can load it themselves. Never put passwords or tokens in an event.

### 2. Create the listener

```bash
cargo run -- make:listener SendWelcomeEmail UserRegistered
```

This writes `src/listeners/send_welcome_email.rs`, declares it in `src/listeners/mod.rs`, and registers it there (step 3). The second argument is the event type. A bare name such as `UserRegistered` is imported from `crate::events::user_registered`, where `make:event` puts it. For an event elsewhere, pass its path, for example `crate::billing::Paid`. The generated file looks like this once you add the body:

```rust
// src/listeners/send_welcome_email.rs
use std::sync::Arc;

use crate::events::user_registered::UserRegistered;

pub async fn handle(event: Arc<UserRegistered>) {
    tracing::info!(id = event.id, email = %event.email, "send the welcome email");
}
```

A listener is any `async fn(Arc<E>)`, or a closure that returns a future. It cannot return an error. Handle failures inside it and log them. Without the event type argument, the stub takes `Arc<()>`, which no event matches, so edit it before use.

### 3. How listeners are registered

`nakara add events` wrote one entry in `src/providers/mod.rs`. You do not edit it:

```rust
Box::new(EventProvider::new().listeners(crate::listeners::register)),
```

Every listener goes in `register` in `src/listeners/mod.rs`. `make:listener` adds the `mod` line and the `emitter.on(..)` line above the `// nakara:items:end` marker:

```rust
// src/listeners/mod.rs
pub mod send_welcome_email;

use nakara::core::{Container, Result};
use nakara::events::Emitter;

pub fn register(emitter: &Emitter, container: &Container) -> Result<()> {
    let _ = (emitter, container);
    emitter.on(send_welcome_email::handle);
    // nakara:items:end
    Ok(())
}
```

Every kernel profile calls `providers::all()`, so the listeners exist in the HTTP server, the queue worker, the scheduler, and console commands. Keep one `EventProvider` per application. A second one fails startup because both use the provider name `events`.

`register` runs once at `boot`, after every provider has bound its services. That is why it takes the container: a listener that needs a service resolves it there and captures it. Change the generated line to a closure:

```rust
use std::sync::Arc;

use nakara::mail::MailManager;

use crate::events::user_registered::UserRegistered;

pub fn register(emitter: &Emitter, container: &Container) -> Result<()> {
    let mailer = container.resolve::<MailManager>()?;
    emitter.on(move |event: Arc<UserRegistered>| {
        send_welcome_email::handle(mailer.clone(), event)
    });
    // nakara:items:end
    Ok(())
}
```

with `handle(mailer: Arc<MailManager>, event: Arc<UserRegistered>)` in the listener file. A missing service makes `register` return an error and stops startup with that message, instead of failing on the first emit.

To make a listener run for one event only, write `emitter.once(..)` instead of `emitter.on(..)`.

Two limits to know:

- Events emitted before `boot`, for example by another provider's `init` or `register`, are not heard by these listeners.
- `make:event` and `make:listener` refuse to run when `src/events.rs` or `src/listeners.rs` exists, because the generator needs a folder with `mod.rs`. Move the file to `src/events/mod.rs` first.
- `make:listener --module blog` writes `src/modules/blog/listeners/<name>.rs`, one file per listener, and registers `crate::modules::blog::listeners::<name>::handle` in `src/listeners/mod.rs`. Do not pass `--single`; the command refuses it. `make:event` still takes `--single` or `--folder` in a module.

For a small application you can skip the registry and list listeners on the provider, `EventProvider::new().on(crate::listeners::send_welcome_email::handle)`. Those run before the ones from `register`.

### 4. Emit the event

`emit` takes the event by value and waits until every listener has finished. Take the `Emitter` from the container with the method of the place you are in:

| Where | How to get the `Emitter` |
| --- | --- |
| HTTP handler | `Inject(emitter): Inject<Emitter>` |
| Queue job | `container.resolve::<Emitter>()` on the `container` argument of `handle` |
| Scheduled task | `context.resolve::<Emitter>()?` |
| Console command | `ctx.resolve::<Emitter>()?` |
| Provider | `ctx.resolve::<Emitter>()` in `boot` or `init` |
| Your own service | Take `Arc<Emitter>` or `Emitter` in `new`. Clones share listeners |

From an HTTP handler:

```rust
use nakara::http::StatusCode;
use nakara::prelude::*;

use crate::events::user_registered::UserRegistered;

#[controller("/users")]
impl UsersController {
    #[post("/")]
    async fn store(
        Inject(users): Inject<UserService>,
        Inject(emitter): Inject<Emitter>,
        Json(input): Json<NewUser>,
    ) -> HttpResult<StatusCode> {
        let user = users.create(input).await.map_err(HttpError::internal)?;
        emitter
            .emit(UserRegistered { id: user.id, email: user.email })
            .await;
        Ok(StatusCode::CREATED)
    }
}
```

From a queue job, a scheduled task, or a command:

```rust
// queue job: `container` is the argument of `handle`; `JobError` is in `nakara::queue`
let emitter = container.resolve::<Emitter>().map_err(|error| {
    JobError::new("events_unavailable", "events are not configured").with_source(error)
})?;
emitter.emit(UserRegistered { id, email }).await;

// scheduled task
context.resolve::<Emitter>()?.emit(UserRegistered { id, email }).await;

// console command
ctx.resolve::<Emitter>()?.emit(UserRegistered { id, email }).await;
```

### Where listeners run

- A listener runs in the process that emitted the event, in the same task. An event emitted in the HTTP server never reaches the queue worker. To do work in the worker, have the listener dispatch a job.
- Because the task is the same, request-scoped services such as `Db`, `Model::query()`, and `View` work inside a listener. Work you `tokio::spawn` from a listener does not carry that scope. Wrap it with `container.scoped(..)`.
- Listeners of one event run one at a time, in registration order. `EventProvider::on` calls come first. The ones from `register` in `src/listeners/mod.rs` follow, in the order of the file.
- `emit` waits for each listener, so a slow one delays the response or job that emitted the event. For work the caller does not need to wait for, spawn a task or dispatch a job.
- Emit after the work is committed. Inside a database transaction, a listener sees the data before commit, and the event stays emitted if the transaction rolls back.
- A listener that panics is logged under `nakara.event` and skipped. The other listeners still run, and `emit` returns normally.
- Emitting an event with no listeners costs one lock and one map lookup. There is no `events` config switch for application events.
- A listener may emit another event or register a listener. The listeners are copied before they run, so nothing is held locked.

### Changing listeners at runtime

Most applications register everything at startup and need nothing else. `Emitter` also has these methods:

| Method | Effect |
| --- | --- |
| `on(listener)` | Runs for every event of that type. Returns a `ListenerId` |
| `once(listener)` | Runs for one event, then is removed |
| `off(id)` | Removes one listener. Returns whether it was registered |
| `clear::<E>()` | Removes every listener of `E` |
| `listener_count::<E>()`, `has_listeners::<E>()` | Inspect the registered listeners |

`EventProvider::once` and `EventProvider::emitter()` give the same access while building the provider list. A provider of your own can resolve the `Emitter` in `boot` and register listeners too. Make it depend on `events` in `dependencies()` so it boots after `EventProvider`.

### Testing

Build an `Emitter` directly, register a listener, and emit. No application is needed:

```rust
use std::sync::{Arc, Mutex};

use nakara::events::Emitter;

#[tokio::test]
async fn listener_receives_the_event() {
    let emitter = Emitter::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    emitter.on(move |event: Arc<UserRegistered>| {
        let log = log.clone();
        async move { log.lock().unwrap().push(event.id) }
    });

    emitter.emit(UserRegistered { id: 7, email: "ana@example.com".into() }).await;

    assert_eq!(*seen.lock().unwrap(), [7]);
}
```

To check what a handler emits, resolve the `Emitter` from `HttpApplication::container()` after the request and register a listener before it.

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
