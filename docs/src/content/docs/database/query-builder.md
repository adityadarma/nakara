---
title: Query Builder
description: Build parameterized selects, inserts, updates, and deletes, and run raw SQL safely.
---

The query builder writes SQL for the connection's driver and binds every value as a parameter. Table and column names are checked as identifiers, so a builder never turns user input into SQL.

Import the traits that carry the methods:

```rust
use nakara::database::{Conditions, Db, QueryChain};
```

## Selecting rows

Start from `Db` (the default connection) or from a `Database` you hold:

```rust
let rows = Db::table("users")?
    .select(["id", "name", "email"])?
    .where_equal("status", "active")?
    .where_greater_than_or_equal("score", 80)?
    .order_by_desc("created_at")?
    .limit(20)
    .offset(40)
    .get()
    .await?;

let first = Db::table("users")?.where_eq("email", email)?.first().await?;
```

`get` returns `Vec<QueryResult>`, and `first` returns `Option<QueryResult>`. Read columns from a row:

| Method | Returns |
| --- | --- |
| `try_get::<T>(column)` | Any type SQLx can decode |
| `try_get_text(column)` | `String` |
| `try_get_bool(column)` | `bool`, also from SQLite integers |
| `try_get_uuid` / `try_get_ulid` | `uuid::Uuid` / `ulid::Ulid` |
| `try_get_json(column)` | `serde_json::Value` |
| `try_get_datetime_utc` / `try_get_naive_datetime` | `chrono` date-times |
| `is_null(column)` | `bool` |

To fill your own struct instead, see [Mapping results to structs](#mapping-results-to-structs).

### Conditions

Every condition method has a readable name and a short alias:

| Method | Alias | SQL |
| --- | --- | --- |
| `where_equal` | `where_eq` | `=` |
| `where_not_equal` | `where_ne` | `!=` |
| `where_greater_than` | `where_gt` | `>` |
| `where_greater_than_or_equal` | `where_gte` | `>=` |
| `where_less_than` | `where_lt` | `<` |
| `where_less_than_or_equal` | `where_lte` | `<=` |

Others:

- `where_in` / `where_not_in` with a list of values
- `where_null` / `where_not_null`
- `where_between` / `where_not_between`
- `where_like` / `where_not_like`
- `where_compare(column, Comparison::..., value)`
- `where_column(column, comparison, table, other_column)` compares two columns
- `where_in_subquery`, `where_not_in_subquery`, `where_exists`, `where_not_exists` take a `Subquery`
- `or_where_eq`, `or_where_equal`, `or_where_in`, `or_where_null`, `or_where_not_null`, `or_where_compare` join with `OR`

Group conditions in parentheses with `where_group`:

```rust
// WHERE active = ? AND (role = ? OR role = ?)
let rows = Db::table("users")?
    .where_eq("active", true)?
    .where_group(|group| group.where_eq("role", "admin")?.or_where_eq("role", "editor"))?
    .get()
    .await?;
```

### Raw conditions

`where_raw` takes a static SQL fragment with `?` placeholders and the values to bind. The fragment must be a string literal (`&'static str`), so it cannot be built from request data:

```rust
let rows = Db::table("users")?
    .where_raw("LOWER(name) = ?", ["ada"])?
    .get()
    .await?;
```

The number of values must match the number of placeholders. `select_raw(sql, alias)` and `order_by_raw(sql, order)` also take only static SQL.

### Joins, grouping, and aggregates

```rust
use nakara::database::Order;

let rows = Db::table("orders")?
    .select(["orders.status"])?
    .inner_join("users", "orders.user_id", "users.id")?
    .count_as("orders.id", "total")?
    .group_by(["orders.status"])?
    .order_by("total", Order::Desc)?
    .get()
    .await?;
```

Join methods are `inner_join`, `left_join`, `right_join`, and `full_outer_join`. Aggregate columns are `count_as`, `sum_as`, `average_as`, `min_as`, and `max_as`. Filter groups with `having_compare` and `or_having_compare`, and use `distinct()` to remove duplicates.

Aggregates that return one value run directly:

```rust
let total = Db::table("orders")?.where_eq("status", "paid")?.count().await?;
let revenue = Db::table("orders")?.sum("amount").await?; // Option<f64>
let any = Db::table("orders")?.where_eq("user_id", 7)?.exists().await?;
```

`average`, `min`, and `max` work the same way as `sum`.

### Row locks

Inside a [transaction](/database/getting-started/#transactions), lock the selected rows with `lock_for_update()` or `lock_for_share()`, optionally followed by `skip_locked()` or `no_wait()`.

## Inserting

```rust
let result = Db::insert_into("users")?
    .value("name", "Ada")?
    .value("email", "ada@example.com")?
    .execute()
    .await?;

let id = result.last_insert_id();
let count = result.rows_affected();
```

Insert several rows in one statement. The first row comes from `value`, and each `row` adds one more with the values in the same column order:

```rust
Db::insert_into("tags")?
    .value("name", "Rust")?
    .value("slug", "rust")?
    .row(["Web", "web"])?
    .row(["CLI", "cli"])?
    .execute()
    .await?;
```

Rows beyond what one statement can bind are split into several statements. Those are atomic only inside a transaction.

### Upserts

```rust
use nakara::database::OnConflict;

Db::insert_into("users")?
    .value("email", "ada@example.com")?
    .value("name", "Ada Lovelace")?
    .on_conflict(OnConflict::columns(["email"])?.update_columns(["name"])?)
    .execute()
    .await?;
```

PostgreSQL and SQLite use `ON CONFLICT (..) DO UPDATE` or `DO NOTHING`. MySQL and MariaDB use `ON DUPLICATE KEY UPDATE`, which applies to whichever unique key conflicts. Without `update_columns`, conflicting rows are skipped (`do_nothing`).

`returning([...])` followed by `.get()` returns the written rows on drivers that support `RETURNING`.

## Updating and deleting

```rust
Db::update("posts")?
    .set("status", "published")?
    .increment("revision", 1)?
    .where_eq("id", post_id)?
    .execute()
    .await?;

Db::delete_from("sessions")?
    .where_less_than("expires_at", now)?
    .execute()
    .await?;
```

`decrement` is the opposite of `increment`.

## Running on another connection or a transaction

`Db` always uses the default connection. To use another one, call the same methods on a `Database`: `database.table(..)`, `database.insert_into(..)`, `database.update(..)`, `database.delete_from(..)`.

Inside a transaction, pass `.using(trx)` to any builder, or call the builder methods on the transaction itself: `trx.table(..)`, `trx.update(..)`.

## Raw SQL

`Database` and `DatabaseTransaction` run SQL with bound values:

```rust
use nakara::database::QueryValue;

let rows = db
    .fetch_all("SELECT id, name FROM users WHERE status = ?", [QueryValue::from("active")])
    .await?;
let row = db.fetch_optional("SELECT * FROM users WHERE id = ?", [QueryValue::from(7_i64)]).await?;
db.execute("UPDATE users SET score = score + ? WHERE id = ?", [5_i64.into(), 7_i64.into()]).await?;
```

Write `?` placeholders. On PostgreSQL, the builders convert them to `$1, $2, ...`; for raw SQL, call `db.placeholders(sql)` to do the same conversion.

The SQL text must come from your code. Put every dynamic value in the values list, never in the string. `execute_trusted(sql)` runs SQL without binds, for fixed statements such as DDL in tests.

`QueryValue` converts from `String`, `&str`, `bool`, `i32`, `i64`, `u32`, `f32`, `f64`, `Vec<u8>`, `serde_json::Value`, `uuid::Uuid`, and `ulid::Ulid`.

## Mapping results to structs

`#[derive(FromQueryResult)]` reads each field from the result column of the same name. Rename with `#[column(name = "...")]`:

```rust
use nakara::database::{FromQueryResult, Model, QueryChain};

#[derive(FromQueryResult)]
struct StatusTotal {
    status: String,
    #[column(name = "total")]
    count: i64,
}

let totals: Vec<StatusTotal> = Order::find()?
    .select(["status"])?
    .count_as("id", "total")?
    .group_by(["status"])?
    .into_model::<StatusTotal>()?
    .all(&db)
    .await?;
```

## Allowlisted sorting and filtering

Never pass a column name from a request straight to the builder. Model queries have allowlist helpers that accept only typed columns:

```rust
use nakara::database::{Model, PageRequest};

let page = PageRequest::from_http(query.page, query.per_page, 25, 100)?;
let users = User::query()?
    .where_allowed_equal(query.filter.as_deref().unwrap_or("status"), "active", &[UserColumn::Status])?
    .order_by_allowed(query.sort.as_deref(), &[UserColumn::Id, UserColumn::CreatedAt])?
    .paginate_page(page)
    .await?;
```

A leading `-` sorts descending (`sort=-created_at`). A name outside the allowlist returns `DatabaseError::Configuration` instead of reaching SQL.

## Pagination

### Offset pages

`PageRequest::new(number, per_page)` starts at page 1. `PageRequest::from_http(number, per_page, default_per_page, max_per_page)` fills missing values from query parameters and caps the page size.

`paginate_page(request)` on a model query returns a `Page<T>` with `items`, `total`, and `request`, plus `total_pages()` and `current_page()`.

For page-by-page iteration, `User::find()?.paginate(&db, 50)` returns a `Paginator` with `fetch_page`, `fetch_and_next`, `num_items`, and `num_pages`.

### Cursors

Cursor pagination costs the same for every page, and new rows do not shift later pages:

```rust
let page = User::find()?
    .cursor_by("id")
    .after(last_seen_id)
    .first(20)
    .all(&db)
    .await?;
```

`before(value)` and `last(count)` page backwards. Rows still come back in ascending order. `cursor_by_columns([...])` with `after_values` and `before_values` handles cursors over several columns.

## Inspecting SQL

`to_sql()` returns the SQL text with placeholders, and `bind_count()` the number of bound values. Both are useful in tests. Neither exposes the values.
