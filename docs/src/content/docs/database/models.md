---
title: Models
description: Map tables to Rust structs with derive(Model), then query, create, update, and delete rows.
---

A model is a Rust struct that maps to one table. `#[derive(Model)]` generates the column list, typed column enum, query entry points, and input types for creating and updating rows.

## Creating a model

```bash
cargo run -- make:model user            # src/models/user.rs, table "users"
cargo run -- make:model user accounts   # table "accounts"
cargo run -- make:model post --module blog  # src/modules/blog/models/post.rs
```

`make:model [name] [table] [--module <module>] [--force] [--dry-run]` writes the file and adds `pub mod` to the nearest `mod.rs`. The table defaults to the name plus `s`. Inside a module the model always goes to `modules/<module>/models/<name>.rs`, so `--single` and `--folder` are not accepted.

## Defining a model

```rust
use chrono::{DateTime, Utc};
use nakara::database::Model;

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "users")]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    #[column(optional)]
    pub bio: Option<String>,
    #[column(auto_create)]
    pub created_at: Option<DateTime<Utc>>,
    #[column(auto_update)]
    pub updated_at: Option<DateTime<Utc>>,
}
```

### Struct attributes

| Attribute | Meaning |
| --- | --- |
| `table = "users"` | Table name. Required |
| `primary_key = "id"` | Primary key column. Defaults to `id` |
| `primary_key_type = "numeric" \| "uuid" \| "ulid"` | How a new primary key is produced (see [ID types](#id-types)) |
| `hooks` | Call the model's `ModelHooks` implementation (see [Hooks](#hooks)) |
| `inputs = "prefixed"` | Name the generated inputs `UserCreate` and `UserUpdate` instead of `Create` and `Update` |

### Field attributes

All field attributes go inside `#[column(...)]`:

| Attribute | Meaning |
| --- | --- |
| `name = "column_name"` | Column name when it differs from the field name |
| `primary` | Marks the primary key field, instead of `primary_key = ..` |
| `required` | Checks at compile time that the field is not an `Option` |
| `optional` | Checks at compile time that the field is an `Option<T>`, for nullable columns |
| `auto_create` | Set to the current time when the row is first saved |
| `auto_update` | Set to the current time on every save |
| `soft_delete` | Deletion time column: `Option<DateTime<Utc>>`, `Option<NaiveDateTime>`, or `Option<i64>` (Unix seconds) |
| `hashed` | A `String` or `Option<String>` password column, hashed on save (see [Hashed columns](#hashed-columns)) |
| `original` | An `Original` snapshot field that enables dirty tracking. Not a column |
| `relation` | A `Loaded<..>` field filled by a preload, such as a relation count. Not a column |

Relationship fields use their own attributes. See [Relationships](/database/relationships/).

### One model per module

The derive generates `Create` and `Update` structs next to the model. Keep one model per module so the names read `users::Create` and `users::Update`. A module with several models adds `inputs = "prefixed"` to each one.

## Typed columns

The derive generates a column enum named `<Model>Column`:

```rust
use nakara::database::{ColumnTrait, Model};

let admins = User::find()?
    .filter(UserColumn::Email.like("%@example.com"))?
    .filter(UserColumn::Id.greater_than(100))?
    .all(&db)
    .await?;
```

`ColumnTrait` provides `eq`/`equal`, `ne`/`not_equal`, `gt`/`greater_than`, `gte`/`greater_than_or_equal`, `lt`/`less_than`, `lte`/`less_than_or_equal`, `is_null`, `is_not_null`, `is_in`, `is_not_in`, `in_subquery`, `not_in_subquery`, `between`, `not_between`, `like`, `not_like`, `contains`, `starts_with`, and `ends_with`. Combine conditions with `Cond::all()` and `Cond::any()`:

```rust
use nakara::database::Cond;

let rows = User::find()?
    .filter(Cond::any().add(UserColumn::Name.eq("Ada")).add(UserColumn::Name.eq("Grace")))?
    .all(&db)
    .await?;
```

Model queries also accept every string-based condition from the [query builder](/database/query-builder/), such as `where_eq("status", "active")`.

## Querying

There are two styles. Both build the same query.

**Connection-less, like SeaORM.** Build the query, then pass the connection when it runs:

```rust
let users = User::find()?.filter(UserColumn::Name.eq("Ada"))?.all(&db).await?;
let user = User::find_by_id(1)?.one(&db).await?;          // Option<User>
let user = User::find_by_id(1)?.one_or_fail(&db).await?;  // error when missing
let total = User::find()?.count(&db).await?;
```

**On the default connection.** `query()` uses the connection of the current task:

```rust
let user = User::query()?.find(1).await?;                 // Option<User>
let user = User::query()?.find_or_fail(1).await?;
let users = User::query()?.where_eq("status", "active")?.get().await?;
let first = User::query()?.order_by_desc("id")?.first().await?;
let exists = User::query()?.where_eq("email", email)?.exists().await?;
```

`query_on(executor)` does the same on a `&Database`, a `Database`, or `&mut DatabaseTransaction`. `.using(trx)` moves a `query()` into a transaction.

Other finishers on a query: `first_or_fail`, `count`, `sum`, `average`, `min`, `max`, `first_or_create(|| model)`, and `update_or_create(|| model, |model| ...)`.

Pagination and allowlisted sorting are described in the [query builder](/database/query-builder/#pagination).

## Creating rows

`Model::create(input)` takes the generated `Create` struct. It holds every column except the primary key and the `auto_create`, `auto_update`, and `soft_delete` columns:

```rust
use nakara::database::Model;

let user = User::create(Create {
    name: "Ada".into(),
    email: "ada@example.com".into(),
    bio: None,
})
.exec()
.await?;          // default connection; `.exec_on(&db)` for another
```

The `create!` macro writes the same call with less code, for models with default input names:

```rust
let user = nakara::database::create!(User {
    name: "Ada".into(),
    email: "ada@example.com".into(),
    bio: None,
})
.exec_on(&db)
.await?;
```

You can also save a struct directly. `save` inserts a model whose primary key is unset (`0`, a nil UUID, or a nil ULID) and updates it otherwise:

```rust
let mut user = User { id: 0, name: "Ada".into(), /* ... */ };
user.save().await?;            // or user.save_on(&db)
```

`model.create()` (or `create_on(executor)`) inserts the model and returns it with the generated key and defaults.

### Many rows

- `User::create_many(models)` inserts each model in order and returns them with their keys. Wrap `create_many_on` in a transaction to make it atomic.
- `User::insert_many(models)?.exec(&db)` sends one `INSERT`. It is faster for large batches but returns only the row count, runs no hooks, and does not fill generated keys. Add `.on_conflict(OnConflict::...)` for upserts.

## Updating rows

`Model::update(model, input)` takes the generated `Update` struct, where every field is an `Option`. `None` leaves the field unchanged:

```rust
let user = User::find_by_id(1)?.one_or_fail(&db).await?;
let user = User::update(user, Update {
    name: Some("Ada Lovelace".into()),
    ..Default::default()
})
.exec_on(&db)
.await?;
```

Or change fields and save:

```rust
let mut user = User::query()?.find_or_fail(1).await?;
user.name = "Ada Lovelace".into();
user.save().await?;
```

### Dirty tracking

Add an `original` field to update only the columns that changed:

```rust
use nakara::database::Original;

#[derive(Model)]
#[model(table = "users")]
pub struct User {
    pub id: i64,
    pub name: String,
    #[column(original)]
    pub original: Original,
}
```

Then `user.is_dirty()` and `user.dirty_columns()` report changes, and `save` writes only those columns.

### Bulk updates and deletes

A bulk statement uses the same conditions as a model query, but it is a single SQL statement. It does not load models, update automatic timestamps, or run hooks:

```rust
User::query()?
    .where_eq("status", "inactive")?
    .bulk_update()?
    .set("status", "archived")?
    .execute()
    .await?;

User::query()?.where_eq("status", "archived")?.bulk_delete()?.execute().await?;
```

`User::update_many()` and `User::delete_many()` are the connection-less forms: add `filter(..)` and finish with `exec(&db)`.

`bulk_delete`, `delete_many`, and `delete_by_id` always remove rows, even for soft-delete models. Load and delete models one by one when soft deletes or hooks must apply.

## Deleting rows

```rust
user.delete().await?;        // soft-deletes when the model has a soft_delete column
user.force_delete().await?;  // always removes the row
user.restore().await?;       // clears the deletion time
User::delete_by_id(1)?.exec(&db).await?;
```

Each method has an `_on(executor)` form.

### Soft deletes

With a `soft_delete` field, `delete` sets the deletion time instead of removing the row, and queries skip deleted rows:

```rust
#[column(soft_delete)]
pub deleted_at: Option<DateTime<Utc>>,
```

```rust
let all = User::query()?.with_trashed().get().await?;
let deleted = User::query()?.only_trashed().get().await?;
```

## Timestamps

`auto_create` and `auto_update` fields are filled when you save through the model. Supported types are `DateTime<Utc>`, `NaiveDateTime`, and `i64` (Unix seconds), optionally wrapped in `Option`. Use the type that matches the migration: `table.timestamps()` creates timestamp columns and `table.epoch_timestamps()` creates `BIGINT` columns. See [Migrations](/database/migrations/#timestamps-and-soft-deletes).

## ID types

| Model field | Migration | New keys |
| --- | --- | --- |
| `id: i64` | `table.id()` | Generated by the database |
| `id: uuid::Uuid` | `table.uuid("id").primary_key()` | Set by the application, or by the model with `primary_key_type = "uuid"` (UUID v7) |
| `id: ulid::Ulid` | `table.ulid("id").primary_key()` | Set by the application, or by the model with `primary_key_type = "ulid"` |

```rust
#[derive(Model)]
#[model(table = "orders", primary_key_type = "uuid")]
pub struct Order {
    pub id: uuid::Uuid,
    pub total: i64,
}
```

The database does not generate UUIDs or ULIDs. Use the same ID type in the model, its foreign keys, and the route parameters.

`table.uuid(name)` and `table.ulid(name)` create `VARCHAR(36)` and `VARCHAR(26)` columns on every driver, and the model reads and writes canonical text. Native `UUID` or `BINARY(16)` columns do not work: the driver-neutral executor binds UUIDs as text, which PostgreSQL and MySQL reject for those types. UUID v7 and ULID keys sort by creation time.

`id()` is `BIGINT UNSIGNED` on MySQL and MariaDB, but model IDs must stay within `i64`.

## Hashed columns

`#[column(hashed)]` hashes a password field with the default hasher when the model is saved. No hook is needed.

```rust
#[derive(Model)]
#[model(table = "users")]
pub struct User {
    pub id: i64,
    pub email: String,
    #[column(hashed)]
    pub password: String,
}

let mut user = User { id: 0, email: "ada@example.com".into(), password: "secret-password".into() };
user.save().await?;           // user.password is now "$argon2id$..."
user.password = "new-password".into();
user.save().await?;           // hashed again
```

- The hasher is the container's `Hash`, built from `HashConfig` (`HASH_DRIVER`). Turn on `hash` with a `hash-*` driver next to `database`. `DatabaseProvider` registers it at startup, and `db:seed` registers it from `HashConfig` because seeders run without providers. Outside the framework, call `nakara::database::set_default_hash(hash)`.
- `save`, `create`, `create_many`, and `Create`/`Update` inputs hash a value that is still plain text after the `before_save`, `before_create`, and `before_update` hooks have run. Hooks therefore see the plain value and can validate it.
- A value that already looks like a bcrypt, Argon2id, or scrypt hash is stored as given, so saving a loaded model does not hash its password again. A new password that happens to look like one is stored unhashed. Validate input before assigning it.
- With dirty tracking (`original`), an unchanged password is not written again.
- `insert_many` and `update_many` bypass models. `insert_many` returns an error for a plain value in a hashed column; hash it first with `Hash::make`.
- The field must be `String` or `Option<String>`. It cannot be combined with `primary`, `auto_create`, `auto_update`, `soft_delete`, `relation`, or `original`.
- Without a default hasher, saving a plain value fails with a configuration error.

## Hooks

Add `hooks` to the model and implement `ModelHooks` with the callbacks you need:

```rust
use nakara::database::{DatabaseResult, Model, ModelHooks};

#[derive(Model)]
#[model(table = "users", hooks)]
pub struct User {
    pub id: i64,
    pub email: String,
}

impl ModelHooks for User {
    async fn before_save(&mut self) -> DatabaseResult<()> {
        self.email = self.email.trim().to_lowercase();
        Ok(())
    }
}
```

Available hooks: `before_save`, `after_save`, `before_create`, `after_create`, `before_update`, `after_update`, `before_delete`, and `after_delete`. A hook that returns `Err` stops the operation. When a `before_*` hook fails, nothing has been written.

Hooks run for `save`, `create`, `Model::create(input)`, `Model::update(model, input)`, and `delete`. They do not run for `insert_many` or bulk statements.
