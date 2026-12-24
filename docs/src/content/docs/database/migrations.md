---
title: Migrations and Seeders
description: Describe tables with the schema builder, run and roll back migrations safely, and seed data.
---

Migrations change the database schema in versioned steps. Seeders fill a database with data. Both are plain Rust files that the application registers explicitly. There is no build-time discovery.

## Where they live

`nakara add database` creates:

```text
src/database/
├── mod.rs              # ApplicationDatabase: the application's DatabaseSource
├── migrations/mod.rs   # nakara::database::migrations![ ... ]
└── seeders/mod.rs      # nakara::database::database_seeders![ ... ]
```

Each registry lists its entries once. The macro declares the modules and builds `all()`:

```rust
// src/database/migrations/mod.rs
nakara::database::migrations![
    m20261124_000001_create_users::CreateUsers,
    m20261124_000002_create_posts::CreatePosts,
    // nakara:items:end
];
```

The generators add entries above the `// nakara:items:end` marker. `src/providers/mod.rs` registers the source with `DatabaseProvider::new().source(crate::database::ApplicationDatabase)`. A package keeps its own migrations and seeders in its crate and exposes another `DatabaseSource`, which the application adds with one more `.source(..)` call.

## Creating a migration

```bash
cargo run -- make:migration create_posts
```

This writes `src/database/migrations/m<YYYYMMDD_HHMMSS>_create_posts.rs` and registers it. The table name comes from the migration name: `create_posts` and `create_posts_table` both create `posts`. Any other name, such as `add_slug_to_posts`, is used as the table name as is; edit the table in the file.

```rust
use nakara::database::migration::{Migration, SchemaBlueprint, SchemaOperation};

pub struct CreatePosts;

impl Migration for CreatePosts {
    fn name(&self) -> &'static str {
        "20261126_101500_create_posts"
    }

    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.create("posts", |table| {
            table.id();
            table.foreign_id("user_id");
            table.string("title", 255).not_null();
            table.text("body");
            table.boolean("published", false);
            table.timestamps();
            table.index("idx_posts_title", "title");
            table.foreign_key("fk_posts_user", "user_id", "users", true);
        })
    }

    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.drop_table("posts")
    }
}
```

Migrations run in the order of their `name()`, which starts with the timestamp. The migrator builds the `SchemaBlueprint` for the connection's driver, so the same migration works on SQLite, PostgreSQL, MySQL, and MariaDB.

## Schema builder

### Column types

| Method | Column |
| --- | --- |
| `id()` | Auto-increment primary key: `INTEGER` on SQLite, `BIGINT` on PostgreSQL, `BIGINT UNSIGNED` on MySQL/MariaDB |
| `uuid(name)` / `ulid(name)` | `NOT NULL` UUID or ULID column, stored as `VARCHAR(36)` / `VARCHAR(26)` text. Not a primary key |
| `foreign_id(name)` | Column that matches `id()` |
| `foreign_uuid(name)` / `foreign_ulid(name)` | Same as `uuid(name)` / `ulid(name)`, named for foreign keys |
| `string(name, length)` | `VARCHAR`, sized to fit MySQL index limits |
| `fixed_string(name, length)` | `VARCHAR` of that length, nullable until you chain `.not_null()`. It is not `CHAR`, which PostgreSQL returns as `bpchar` and the driver cannot decode |
| `text(name)` | Long text |
| `integer(name)` / `big_integer(name)` | Integers |
| `decimal(name, precision, scale)` | Exact numbers |
| `boolean(name, default)` | Boolean with a default |
| `timestamp(name)` | Timestamp |
| `epoch_time(name)` | `BIGINT` Unix seconds |

Column methods return the SeaQuery `ColumnDef`, so you can chain `.not_null()`, `.null()`, `.unique_key()`, `.default(..)`, and other SeaQuery options.

`id()` is only available when creating a table. `uuid(name)` and `ulid(name)` do not set a primary key, because the column may hold any identifier. Chain `.primary_key()` to make one the key: `table.uuid("id").primary_key();`. The database never generates UUIDs or ULIDs; see [ID types](/database/models/#id-types).

### Indexes and foreign keys

- `table.index(name, column)` adds an index. It is created inline on MySQL and as a separate statement on SQLite and PostgreSQL.
- `table.foreign_key(name, column, referenced_table, cascade)` references the `id` of another table. `cascade = true` deletes child rows with their parent.

### Timestamps and soft deletes

Pick one format per table:

```rust
schema.create("posts", |table| {
    table.id();
    table.timestamps();     // created_at, updated_at: nullable timestamps
    table.soft_deletes();   // deleted_at: nullable timestamp
})

schema.create("events", |table| {
    table.id();
    table.epoch_timestamps();    // created_at, updated_at: nullable BIGINT seconds
    table.epoch_soft_deletes();  // deleted_at: nullable BIGINT seconds
})
```

Timestamps are `TIMESTAMPTZ` on PostgreSQL and `DATETIME` on MySQL and MariaDB. The columns are nullable and have no database default. They are filled by the model's `auto_create`, `auto_update`, and `soft_delete` fields, not by the migration. Use `Option<..>` fields in the model for these columns.

### Changing a table

Never edit a migration that has already run. Write a new one:

```rust
fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
    schema.alter("posts", |table| {
        table.string("summary", 255).null();       // add a column
        table.rename_column("title", "headline");
    })
}

fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
    schema.alter("posts", |table| {
        table.rename_column("headline", "title");
        table.drop_column("summary");
    })
}
```

Inside `alter`, the column methods from the table above add columns. `rename_column`, `drop_column`, and the `change_*` methods are available only in `alter`.

Change a column's type with `change_string`, `change_text`, `change_integer`, `change_big_integer`, `change_timestamp`, or `change_epoch_time`:

```rust
schema.alter("posts", |table| {
    table.change_text("summary").null();
})
```

On MySQL and MariaDB this is `MODIFY COLUMN`, which replaces the whole definition, so state nullability and defaults again. Incompatible type changes can fail or lose precision.

:::caution
SQLite cannot change a column's type. A `change_*` call on SQLite returns an error before any DDL runs. Write a migration that creates a new table, copies the data, and swaps the tables. Back up the data before you change or drop columns.
:::

For anything the blueprint does not cover, `schema.create_builder(name)` gives access to the SeaQuery table builder.

## Running migrations

```bash
cargo run -- migrate                       # run every pending migration
cargo run -- migrate 20261126_101500_create_posts   # run up to one migration
cargo run -- migrate:status                # list migrations and their batch
cargo run -- migrate:rollback              # roll back the latest batch
```

`migrate` and `migrate:rollback` accept `--connection <name>` and `--lock-timeout <seconds>`. `migrate:status` accepts `--connection <name>`. In a release build, run `./target/release/<app> migrate`.

:::caution
`migrate:rollback` runs `down()`, which can drop tables and data. Back up production databases before rolling back.
:::

Each connection has its own `schema_migrations` table that records the name, batch, and time of each migration. Migrations on different connections are independent. `serve` and `db:seed` do not run pending migrations, so run `migrate` as a deploy step.

PostgreSQL, MySQL, and MariaDB need the server and the target database to exist. SQLite creates the file.

### Migration locks

`migrate` and `migrate:rollback` hold a lock while they read the history and change the schema. When several servers run `migrate` at the same time during a deploy, each migration runs once. The others wait, then find nothing pending.

| Driver | Lock |
| --- | --- |
| PostgreSQL | Session advisory lock (`pg_try_advisory_lock`), scoped to the database |
| MySQL, MariaDB | `GET_LOCK` named `nakara_migrations:<hash of the database name>`, because named locks are server-wide |
| SQLite | OS file lock on `<database file>.migrate.lock` next to the database. The file stays; add it to `.gitignore`. In-memory databases are not locked |

The default wait is 300 seconds. `--lock-timeout 0` tries once. When the wait runs out, the command fails without changing the schema and explains how to find the lock holder.

PostgreSQL and MySQL locks are held by a dedicated connection outside the application pool, so they work with `DB_MAX_CONNECTIONS=1`. Locks cannot go stale: the server releases them when the connection closes, and the OS releases the file lock when the process exits, including after a crash. `migrate:status` and `db:seed` take no lock.

## Tables for other packages

Some drivers of other packages store data in the database. These commands write the matching migration:

| Command | Default table | Used by |
| --- | --- | --- |
| `make:session-table [table]` | `sessions` | The `database` session driver |
| `make:cache-table [table]` | `cache` | The `database` cache store |
| `make:queue-table [table]` | `jobs` | The `database` queue driver |
| `make:access-token-table [table] [--uuid\|--ulid]` | `auth_access_tokens` | The `token` authentication guard |

Pass a table name when your config uses another one. Run `migrate` afterwards.

`make:access-token-table` writes a `BIGINT` `user_id`, which matches `table.id()` on the users table. When the users table has a UUID or ULID key, add `--uuid` or `--ulid` so `user_id` is a `VARCHAR(36)` or `VARCHAR(26)` column of the same type.

## Seeders

```bash
cargo run -- make:seeder demo_users
```

This writes `src/database/seeders/demo_users.rs` and adds it to `src/database/seeders/mod.rs`:

```rust
use nakara::database::{Database, QueryChain, seeder::{DatabaseSeedFuture, DatabaseSeeder}};
use nakara::prelude::*;

pub struct DemoUsers;

impl DatabaseSeeder for DemoUsers {
    fn name(&self) -> &'static str {
        "demo_users"
    }

    fn run<'a>(&'a self, db: &'a Database, _app: &'a Application) -> DatabaseSeedFuture<'a> {
        Box::pin(async move {
            let exists = db.table("users")?.where_eq("email", "demo@example.com")?.exists().await?;
            if !exists {
                db.insert_into("users")?
                    .value("name", "Demo")?
                    .value("email", "demo@example.com")?
                    .execute()
                    .await?;
            }
            Ok(())
        })
    }
}
```

`run` receives the selected connection and the `Application`, so a seeder can read other config with `app.config::<T>()`. Make seeders safe to run more than once.

```bash
cargo run -- db:seed                  # every seeder, in registry order
cargo run -- db:seed demo_users       # one seeder
cargo run -- db:seed --connection pgsql
```

Seeders never run during `migrate` or `serve`.

## Generator rules

- Names for `make:migration`, `make:seeder`, and the `make:*-table` commands must be snake_case Rust identifiers: `a-z`, `0-9`, and single `_`, not starting with a digit or `_`.
- Names become module names, so Rust keywords (`match`, `type`, ...) and `std`, `core`, `alloc`, and `nakara` are rejected.
- The generator directories default to `src/database/migrations`, `src/database/seeders`, and `src/models`. Change them with the `migrations`, `seeders`, and `models` keys of `[package.metadata.nakara.database]` in the application's `Cargo.toml`.
