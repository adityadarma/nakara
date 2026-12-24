---
title: Database Getting Started
description: Configure SQLite, PostgreSQL, MySQL, or MariaDB connections and run queries and transactions.
---

`nakara-database` talks to SQLite, PostgreSQL, MySQL, and MariaDB through [SQLx](https://docs.rs/sqlx), and builds SQL with parameterized builders. On top of that it provides [models](/database/models/), [relationships](/database/relationships/), and [migrations and seeders](/database/migrations/).

## How it works

The database layer combines two libraries with Nakara's own model API:

- [SeaQuery](https://docs.rs/sea-query) builds the SQL text and its bound values for each database.
- [SQLx](https://docs.rs/sqlx) runs the statements and manages the connection pools.
- Nakara adds the query builder, models, relationships, pagination, migrations, and seeders on top.

A few choices follow from this:

- **Values are always bound.** The builders never paste values into SQL text, so user input cannot change a query.
- **SQL stays visible.** You can always see what a query does, and raw SQL is available when the builders are not enough.
- **No N+1 by accident.** Relationships are loaded with one extra query per relationship (`preload`), not one per row.
- **It works without HTTP.** Jobs, scheduled tasks, and console commands use the same database code as controllers.

## Installing

Pick a driver when you create the project, or add the package later:

```bash
nakara new blog --profile http --with database --driver database=postgres
# or, in an existing project
nakara add database --driver database=sqlite
```

Without `--driver`, the CLI picks `sqlite`. You can pass `--driver database=...` more than once to configure several connections.

| Driver | Cargo feature | Connection name | Default port |
| --- | --- | --- | --- |
| SQLite | `database-sqlite` | `sqlite` | none |
| PostgreSQL | `database-postgres` | `pgsql` | 5432 |
| MySQL | `database-mysql` | `mysql` | 3306 |
| MariaDB | `database-mysql` | `mariadb` | 3306 |

MariaDB uses the MySQL driver of SQLx. The `database` feature alone carries no driver: a build without any `database-*` feature fails with a `compile_error!`.

The CLI writes:

- `src/config/database.rs` with one connection per chosen driver,
- `src/database/mod.rs` with the application's `ApplicationDatabase` source, plus `src/database/migrations/mod.rs` and `src/database/seeders/mod.rs`,
- `DatabaseProvider::new().source(crate::database::ApplicationDatabase)` in `src/providers/mod.rs`,
- the `DB_*` lines in `.env.example`.

## Configuration

The generated config is a struct literal. This one was generated with the `sqlite` and `postgres` drivers:

```rust
use nakara::core::env::{self, EnvError};
use nakara::database::DatabaseConfig;

pub fn database() -> Result<DatabaseConfig, EnvError> {
    Ok(DatabaseConfig {
        default: env::string("DB_CONNECTION").default("sqlite").into(),
        connections: [
            (
                "sqlite".into(),
                nakara::database::ConnectionConfig {
                    driver: nakara::database::DatabaseDriver::Sqlite,
                    database: env::string("DB_DATABASE").into(),
                    max_connections: env::parse("DB_MAX_CONNECTIONS").into(),
                    min_connections: env::parse("DB_MIN_CONNECTIONS").into(),
                    acquire_timeout: env::parse("DB_ACQUIRE_TIMEOUT").into(),
                    idle_timeout: env::parse("DB_IDLE_TIMEOUT").into(),
                    max_lifetime: env::parse("DB_MAX_LIFETIME").into(),
                    ..Default::default()
                },
            ),
            (
                "pgsql".into(),
                nakara::database::ConnectionConfig {
                    driver: nakara::database::DatabaseDriver::Postgres,
                    host: env::string("DB_HOST").into(),
                    port: env::parse("DB_PORT").into(),
                    username: env::string("DB_USERNAME").into(),
                    password: env::string("DB_PASSWORD").into(),
                    database: env::string("DB_DATABASE").into(),
                    ssl_mode: env::parse::<nakara::database::SslMode>("DB_SSL_MODE").into(),
                    max_connections: env::parse("DB_MAX_CONNECTIONS").into(),
                    min_connections: env::parse("DB_MIN_CONNECTIONS").into(),
                    acquire_timeout: env::parse("DB_ACQUIRE_TIMEOUT").into(),
                    idle_timeout: env::parse("DB_IDLE_TIMEOUT").into(),
                    max_lifetime: env::parse("DB_MAX_LIFETIME").into(),
                    ..Default::default()
                },
            ),
        ]
        .into(),
        events: env::parse("DB_EVENTS").into(),
    })
}
```

- `default` names the connection used when code does not ask for one. It must be a key of `connections`.
- `connections` maps a name to a `ConnectionConfig`. Every connection has its own driver.

Only the default connection must be fully configured. Other connections are checked when something opens them, so a config can list connections whose variables are not set.

Without a database config at all, the framework uses one SQLite connection named `sqlite` on `app.db`.

### Variables

All connections read the same `DB_*` variables.

| Variable | Default | Meaning |
| --- | --- | --- |
| `DB_CONNECTION` | the first driver chosen | Name of the default connection |
| `DB_HOST` | none | Server host (not SQLite) |
| `DB_PORT` | 5432 PostgreSQL, 3306 MySQL/MariaDB | Server port |
| `DB_USERNAME` | none | User name |
| `DB_PASSWORD` | none | Password |
| `DB_DATABASE` | `app.db` for SQLite | Database name, or the file path for SQLite |
| `DB_SSL_MODE` | `prefer` | PostgreSQL only in the generated config: `disable`, `prefer`, `require`, `verify-ca`, `verify-full` |
| `DB_MAX_CONNECTIONS` | 10 | Pool size |
| `DB_MIN_CONNECTIONS` | 0 | Connections kept open |
| `DB_ACQUIRE_TIMEOUT` | 30 | Seconds to wait for a free connection |
| `DB_IDLE_TIMEOUT` | 600 | Seconds before an idle connection closes |
| `DB_MAX_LIFETIME` | 1800 | Seconds before a connection is replaced |

Special characters in the user name or password are percent-encoded for you. Error messages never contain the password.

### URL or separate fields

`ConnectionConfig` also has a `url` field. Use either `url` or the separate fields, never both:

```rust
nakara::database::ConnectionConfig {
    driver: nakara::database::DatabaseDriver::Postgres,
    url: env::string("DATABASE_URL").into(),
    ..Default::default()
}
```

The URL scheme must match the driver: `sqlite:`, `postgres://` or `postgresql://`, `mysql://`, or `mariadb://` (a MariaDB connection also accepts `mysql://`).

### Several connections

Add more entries to `connections` with their own variables, for example a read-only reporting database:

```rust
(
    "reporting".into(),
    nakara::database::ConnectionConfig {
        driver: nakara::database::DatabaseDriver::Postgres,
        url: env::string("REPORTING_DATABASE_URL").into(),
        ..Default::default()
    },
),
```

`DatabaseProvider` opens the default connection while the application boots and the other connections when they are first used. Every database command accepts `--connection <name>`.

## Running queries

`Db` is the connection-less entry point to the default connection:

```rust
use nakara::database::{Db, QueryChain};

let todos = Db::table("todos")?
    .where_eq("done", false)?
    .order_by_desc("id")?
    .get()
    .await?;

for row in &todos {
    let id: i64 = row.try_get("id")?;
    let title = row.try_get_text("title")?;
}
```

See the [query builder](/database/query-builder/) for inserts, updates, deletes, joins, and aggregates. Most code uses [models](/database/models/) instead of raw rows.

### Which connection is used

HTTP requests, queue jobs, scheduled tasks, and console commands run inside the container scope of their application. `Db` and `Model::query()` use the database of that scope, so several applications in one process, such as parallel tests, never share a connection. Outside a scope they use the connection registered by the last `DatabaseProvider` that booted.

`tokio::spawn` does not carry the scope. Wrap spawned work with `nakara::database::scoped`:

```rust
let container = container.clone();
tokio::spawn(async move {
    nakara::database::scoped(&container, async {
        // Db and models use this application's database here.
    })
    .await
});
```

### Injecting the database

`DatabaseProvider` binds the default `Database` and all pools (`Pools`) in the container:

```rust
use nakara::database::{Database, Pools};
use nakara::prelude::*;

#[get("/reports")]
async fn reports(Inject(pools): Inject<Pools>) -> HttpResult<StatusCode> {
    let reporting = Database::named(&pools, "reporting")
        .ok_or_else(|| HttpError::internal("reporting connection is not configured"))?;
    let rows = reporting.table("orders")?.get().await.map_err(HttpError::internal)?;
    Ok(StatusCode::OK)
}
```

Pass a `Database` (or `&Database`) to the `*_on` and `.all(&db)` methods of models and builders to run a query on it.

## Transactions

`Db::transaction` commits when the closure returns `Ok` and rolls back on `Err` or panic. Pass the transaction to each query with `.using(trx)`:

```rust
use nakara::database::{DatabaseError, Db, Model, QueryChain};

let order = Db::transaction(|trx| Box::pin(async move {
    let order = Order::query()?.using(trx).find_or_fail(id).await?;
    Db::update("orders")?
        .set("status", "paid")?
        .where_eq("id", id)?
        .using(trx)
        .execute()
        .await?;
    Ok::<_, DatabaseError>(order)
}))
.await?;
```

The future may borrow only `trx`. Clone or move other data into the closure. When the code must borrow its surroundings, open the transaction by hand:

```rust
let mut trx = Db::begin().await?;
trx.update("orders")?.set("status", "paid")?.where_eq("id", id)?.execute().await?;
trx.commit().await?;
```

A transaction dropped without `commit` rolls back.

## Query observability

The framework never logs SQL text or bind values. At `debug`, the target `nakara.database.query` records the operation, duration, row count, and number of binds. SQL text reaches only the listeners you register, and only when `DB_EVENTS=true` (see [Events](../../digging-deeper/events/)). Bind values are never part of an event.

To find N+1 patterns in a request or job, run it inside a `QueryObserver` scope:

```rust
use nakara::database::QueryObserver;

let observer = QueryObserver::warn_after(3);
let response = observer.scope(handle_request()).await;
```

When the same query shape repeats three times, the target `nakara.database.n_plus_one` logs a warning with a hash of the query shape. Use `preload` (see [relationships](/database/relationships/)) to remove the repeated queries. With the `database-http` feature, add `HttpMiddleware::new(nakara::database::observe_queries_http)` to observe every HTTP request the same way.
