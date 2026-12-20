# Database & ORM Architecture

## Rust Modular Framework --- Architecture Specification

**Status:** Proposed architecture\
**Primary database:** PostgreSQL\
**Initial drivers:** SQLx\
**SQL construction:** SeaQuery\
**ORM:** Custom implementation\
**Design goal:** ergonomic developer experience with
Rust-native safety, explicit async execution, modular internals, and
minimal runtime overhead.

------------------------------------------------------------------------

## 1. Objectives

Build a reusable database subsystem for a modular Rust framework. The
subsystem should provide:

-   A database abstraction independent from application business logic.
-   A fluent query builder comparable to established JavaScript query
    builders.
-   An optional Active Record-style Model API.
-   Type-safe mapping between Rust structs and database rows where
    practical.
-   Relationship loading without accidental N+1 queries.
-   Connection pooling, transactions, migrations, pagination, and schema
    operations.
-   A path to support PostgreSQL first, then MySQL and SQLite.
-   Clear escape hatches for raw SQL and database-specific features.
-   Modular features so applications can enable only what they need.

### Non-goals for the first release

-   Reimplementing a SQL parser or SQL dialect engine.
-   Supporting every database feature from day one.
-   Runtime reflection-heavy model mapping.
-   Hiding SQL behavior so completely that developers cannot reason
    about generated queries.
-   Replacing SQLx or SeaQuery internals.

------------------------------------------------------------------------

## 2. Core technology decisions

  -----------------------------------------------------------------------
  Concern                 Technology /            Responsibility
                          implementation          
  ----------------------- ----------------------- -----------------------
  SQL generation          SeaQuery                Build SQL statements
                                                  and dialect-specific
                                                  syntax

  Database driver         SQLx                    Async execution, row
                                                  fetching, connection
                                                  pool

  ORM API                 Custom                  Models, query API,
                                                  relations, scopes,
                                                  hydration

  Migration               Custom runner +         Versioned schema
                          SeaQuery schema support changes

  Serialization           Optional `serde`        JSON serialization, not
                                                  the core row-mapping
                                                  mechanism

  Async runtime           Tokio initially         Async execution runtime

  HTTP integration        Axum adapter, optional  Request/application
                                                  integration, not
                                                  database core
  -----------------------------------------------------------------------

**Important distinction:** SeaQuery creates SQL and bind values; it does
not execute queries or manage connections. SQLx executes statements and
manages pools. The custom ORM connects these pieces and defines the
public API.

Use compatible, pinned versions of SQLx and SeaQuery. Verify feature
flags and supported database versions during implementation.

### Current migration state

`nakara-database` exposes the custom SQLx-backed `Database`, `Pool`, `Pools`,
`QueryBuilder`, mutation builders, `Identifier`, `QueryValue`, and
`QueryResult` APIs. Querying supports validated table and column identifiers,
parameterized equality filters, ordering, limit/offset, `get`, `first`,
`exists`, `count`, and dialect-aware SQL inspection through `to_sql` without
exposing bind values. Mutations support parameterized insert, update, delete,
affected-row results, and `RETURNING` rows on PostgreSQL and SQLite.

`DatabaseProvider` binds the default `Database` and named `Pools`. The built-in
session database driver uses those SQLx pools directly. Migration history,
seeding, and CLI scaffold use the same SQLx execution path and SeaQuery schema
compiler.

The migration CLI executes `migrate`, `migrate:status`, and
`migrate:rollback` through `Migrator::{up,status,rollback}`. It preserves
existing migration names, history-table
format, SQLx-backed PostgreSQL/MySQL/SQLite locks, and backend-specific DDL
transaction behavior. Scaffolded seeders implement `DatabaseSeeder` and
receive `Database`.

SeaORM has been removed. Models use `#[derive(Model)]` to generate explicit
metadata and hydration. Manual `Model` implementations remain supported for
unusual mappings. Application repositories use model methods and parameterized builders, raw
SQLx execution where needed, and `Db::transaction` for atomic writes.

The ORM API includes `#[derive(Model)]` with typed `<Model>Column` enums,
SeaORM-style `find()` / `filter` / `all(&db)`, `save`/`create`/`delete` on
model instances, soft deletes, paginators, and relations with `preload`.

### Model fields

`#[derive(Model)]` reads attributes from the struct and its fields:

| Attribute | Where | Meaning |
| --- | --- | --- |
| `table = "users"` | struct | table name (required) |
| `primary_key = "id"` | struct | primary key column, default `id` |
| `primary` | field | marks the primary key field instead of `primary_key` |
| `column = "name"` | field | column name when it differs from the field |
| `auto_create` | field | set to the current time on first save |
| `auto_update` | field | set to the current time on every save |
| `original` | field | `Original` snapshot enabling dirty tracking; not a column |
| `soft_delete` | field | `Option<DateTime<Utc>>`; `delete` stamps it instead of removing the row |
| `relation` | field | relation property, not a column; see below |
| `hooks` | struct | call the model's `ModelHooks` implementation |

`auto_create` and `auto_update` work on `DateTime<Utc>`, `NaiveDateTime`, `i64`
(Unix epoch seconds), and `Option` of those. `soft_delete` supports the same
optional timestamp types, so `Option<i64>` is suitable for `deleted_at` epoch
timestamps. Primary keys can be numeric, `Uuid`, or `ulid::Ulid`. Numeric is
the default and is generated by the database. Add `primary_key_type = "uuid"`
or `primary_key_type = "ulid"` to generate the key in the ORM during `create`
or `save`; initialize these fields with `Uuid::nil()` or `Ulid::nil()`. UUIDs
generated by the ORM use UUID v7.
Every column field type must convert into `QueryValue` (`String`, integers up
to `i64`, `bool`, `f64`, `Vec<u8>`, `serde_json::Value`, `Uuid`, `Ulid`, chrono
types, and `Option` of those).

### Saving models

A model is unsaved while its primary key is `NULL` or `0`.

```rust
let mut todo = Todo { id: 0, owner_id, title, done: false };
todo.save().await?;          // INSERT; todo.id now holds the generated key
todo.done = true;
todo.save().await?;          // UPDATE all columns by primary key
todo.delete().await?;
let todo = Todo { id: 0, .. }.create().await?; // insert and return
```

`save` and `create` use `INSERT ... RETURNING` on PostgreSQL and SQLite, and
read the row back by `last_insert_id` on MySQL and MariaDB. They fill in
database defaults and `auto_*` fields. `save_on(&mut *trx)`, `create_on`, and
`delete_on` run on an explicit executor such as a transaction.

### Dirty tracking, merge, hooks, and helpers

- **Dirty tracking.** Add `#[column(original)] original: Original` (with
  `#[serde(skip)]` when serialized). Loading or saving takes a snapshot;
  `save` then updates only changed columns and runs no query, hooks, or
  `auto_update` when nothing changed. `is_dirty()` and `dirty_columns()` report
  the difference. Without the field, `save` writes every column.
- **`merge`.** `user.merge([("name", "Ada")])?` assigns columns by name with
  type checks and saves nothing. Unknown columns and wrong types are errors.
- **Hooks.** Implement `ModelHooks` (`before_save`, `after_create`, ...) and
  add `#[model(hooks)]`. Order for a new model: `before_save`, `before_create`,
  insert, `after_create`, `after_save`; changed existing models use the
  `update` pair; `delete` runs `before_delete` and `after_delete`. An `Err`
  from a `before_*` hook stops the write.
- **`first_or_create` / `update_or_create`.** On `ModelQuery`; the query's
  conditions are the search. The check and the insert are separate statements,
  so rely on a unique index where concurrent callers can race.
- **`create_many` / `create_many_on`.** Sequential inserts that return the
  models with their keys. Use `create_many_on(&mut *trx, ..)` to make them
  atomic.
- **Soft delete.** A `#[column(soft_delete)]` field makes queries skip deleted
  rows (`with_trashed()` and `only_trashed()` change that), `delete` stamp the
  field, `restore` clear it, and `force_delete` remove the row. `delete_by_id`
  and `delete_many` always remove rows.
- **Bulk insert.** `Model::insert_many(models)?.exec(&db)` is one multi-row
  `INSERT` (split below the driver's bind limit). It returns a row count,
  fills no keys, and runs no hooks. `create_many` inserts one by one and
  returns the models with their keys.
- **Counts.** `User::posts().count_into(|user, n| user.post_count = n.into())`
  passed to `preload` stores a per-parent count from one grouped query
  (`HasMany` and `ManyToMany`), like Lucid's `withCount`. Keep the count in a
  `#[column(relation)] Loaded<i64>` field.

### Relations

Relations are not declared in the macro. Define them as functions on the
model, and add a `#[column(relation)]` field that receives the loaded rows:

```rust
#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "users")]
pub struct User {
    pub id: i64,
    pub name: String,
    #[column(relation)]
    pub posts: Loaded<Vec<Post>>,
}

impl User {
    pub fn posts() -> HasMany<User, Post> {
        HasMany::new(
            "user_id",                       // foreign key column on posts
            |user: &User| user.id,           // parent key
            |post: &Post| post.user_id,      // child key
            |user, posts| user.posts = posts.into(),
        )
    }
}

let users = User::query()?
    .preload(User::posts())
    .preload(User::roles().constrain(|q| q.order_by_asc("name")))
    .get()
    .await?;
```

`HasMany`, `HasOne`, `BelongsTo`, `ManyToMany`, and `HasManyThrough` cover the
usual relation kinds. `User::posts().load(&mut users, &db)` fills a relation on
models you already fetched (`PreloadExt`). A `constrain` closure can call
`preload` itself to nest relations. Each `preload` runs one batched `WHERE IN` query on the same executor
as the main query, including inside a transaction. `constrain` adds
conditions, ordering, or nested preloads to the relation query, like Lucid's
preload callback. A `Loaded<T>` is `None` until loaded, so "not loaded" and
"no rows" stay distinct. Keys can be integers, text, or UUIDs. A model that is
the target of `BelongsTo` or `ManyToMany` must be `Clone`, because one row can
belong to several parents. `ModelQuery::count`, `paginate`, and `exists` agree with `get`: joins count in
place, and `DISTINCT`, `GROUP BY`, and `HAVING` count the query's own rows. A type cannot hold another type that holds it back
inline; use `Box` or leave one side without the relation field.

Add `#[serde(skip)]` to a relation field to keep it out of JSON output.

### Module boundary

Use `nakara::database::builder` for SQL construction and execution without a
model type: `QueryBuilder`, predicates, joins, mutations, `QueryValue`, and
transaction mutation builders. Use `nakara::database::orm` for typed model
hydration and metadata: `Model`, pages, and relations. Root re-exports remain
for concise imports, but application code should import the appropriate layer
explicitly.

### Querying models

The model API follows SeaORM: `find()` starts a query with no connection,
typed columns build conditions, and the terminal call takes the connection.

```rust
use nakara::database::{ColumnTrait, Conditions, Cond, Model, QueryChain};

let users = User::find()?
    .filter(UserColumn::Status.eq("active"))?
    .filter(UserColumn::Name.contains("a").or(UserColumn::Id.is_in([1, 2])))?
    .order_by_desc(UserColumn::Id)?
    .all(&db)
    .await?;

let user = User::find_by_id(1)?.one(&db).await?;
let total = User::find()?.count(&db).await?;

let mut pages = User::find()?.paginate(&db, 25);   // pages count from 0
let first = pages.fetch_page(0).await?;
let page_count = pages.num_pages().await?;

User::update_many()?.set("status", "archived")?
    .filter(UserColumn::Id.is_in([4, 5]))?.exec(&db).await?;
User::delete_by_id(4)?.exec(&db).await?;
User::delete_many()?.filter(UserColumn::Status.eq("archived"))?.exec(&db).await?;
User::insert_many(users)?.exec(&db).await?;       // one multi-row INSERT
```

`<Model>Column` is generated by the derive (for `User`, `UserColumn`). Its
methods (`eq`, `ne`, `gt`, `gte`, `lt`, `lte`, `is_null`, `is_in`, `between`,
`like`, `contains`, `starts_with`, `ends_with`, and negations) return a `Cond`.
`Cond::all()` and `Cond::any()` group conditions, and `and`/`or` combine two.
A reusable scope is a function returning a `Cond`:
`fn active() -> Cond { UserColumn::Status.eq("active") }`. `contains`,
`starts_with`, and `ends_with` match `%`, `_`, and `\` literally. The `Executor`
passed to a terminal call can be `&db`, `&mut *trx`, or a cloned `Database`.

The default-connection form skips the connection argument:

```rust
let user = User::query()?.find(user_id).await?;              // Option<User>
let page = User::query()?.order_by_asc("id")?
    .paginate_page(PageRequest::new(1, 25)?).await?;
```

`Model::query` returns a `ModelQuery<Self>` that selects `Model::COLUMNS` when
generated by `#[derive(Model)]`. It wraps a `QueryBuilder` and forwards to it,
so the builder and the ORM share one set of chainable methods: `where_*` live in
the `Conditions` trait and projection, joins, ordering, and limits live in
`QueryChain`. `QueryBuilder`, `UpdateBuilder`, `DeleteBuilder`, `ConditionBuilder`,
and `ModelQuery` all implement `Conditions`; `QueryBuilder` and `ModelQuery`
also implement `QueryChain`. Import the traits (they are in
`nakara::database::prelude`) to chain. `ModelQuery` adds only terminal methods
that return models: `get`, `first`, `first_or_fail`, `paginate`, plus `count`
and `exists`. Call `into_builder()` to drop back to untyped rows. Selects also run inside a
transaction: `tx.table("users")?` returns a `QueryBuilder` bound to the
transaction, and `ModelQuery::<User, _>::on(&mut tx)` does the same for models.
Use `database.table("...")` only for untyped queries, aggregates, or custom
projections that do not hydrate one model type.

### Default connection and `Db`

Services and repositories do not carry a `Database` handle. `DatabaseProvider`
registers the application's database as the default connection, and these
entry points use it:

- `Model::query()` (then `get`, `first`, `find(key)`, `find_or_fail(key)`, `paginate_page`) and `model.save()` / `delete()`
- `Db::table`, `Db::insert_into`, `Db::update`, `Db::delete_from`

Resolution order is a task-scoped connection first, then the registered
default. `DatabaseProvider` registers a task scope in the container, and every
runner applies it around its work through `Container::scoped`: HTTP requests,
queue jobs, scheduled tasks, and console commands. A container built by hand
(in tests) binds `TaskScopes::new().with(DatabaseScope::new(db))`. `database.scope(future)` sets the task-scoped one by hand. Scoping keeps several
applications in one process, such as parallel tests, from sharing a
connection. Tasks you `tokio::spawn` inside a scope do not inherit it and use
the registered default; wrap their body in `container.scoped(..)` or
`nakara::database::scoped(container, ..)`.

Explicit connections stay available: `Model::find()?.all(&db)`,
`Model::query_on(&database)`, or `database.table("users")`.

### Transactions and model writes

Open a transaction with `Db::transaction`, which commits when the closure
returns `Ok` and rolls back on `Err` or panic. Pass the transaction to each
query with `.using(trx)`:

```rust
let order = Db::transaction(|trx| Box::pin(async move {
    let order = Order::query()?.using(trx).find_or_fail(id).await?;
    Db::update("orders")?.set("status", "paid")?.where_eq("id", id)?
        .using(trx).execute().await?;
    Ok::<_, DatabaseError>(order)
})).await?;
```

`using` exists on `QueryBuilder`, `InsertBuilder`, `UpdateBuilder`,
`DeleteBuilder`, and `ModelQuery`. A query without `.using(trx)` runs on the
default connection, outside the transaction. The closure returns a boxed
`Send` future that may borrow only `trx`; clone or move other data into it. Code
that must borrow its environment can use `Db::begin()` and `commit()`.
`preload` runs on the query's own executor, so `.using(trx)` also moves its
relation queries into the transaction.

Models never open or commit a transaction implicitly. `Model` supplies table
metadata, typed hydration, and reads; writes stay explicit in the builder
layer. A single write may execute directly on `Database`. For atomic work
across several writes, callers own one `DatabaseTransaction`:

```rust
let mut tx = database.begin().await?;
tx.insert_into("orders")?.value("user_id", user_id)?.execute().await?;
tx.insert_into("order_items")?.value("order_id", order_id)?.execute().await?;
tx.commit().await?;
```

Dropping an uncommitted transaction rolls it back.

### Expression coverage

The builder supports equality/inequality, comparisons, null checks, `IN` /
`NOT IN`, `BETWEEN` / `NOT BETWEEN`, `LIKE` (with `%` and `_` escaped in
`contains`/`starts_with`/`ends_with`), grouped `AND`/`OR` predicates, subqueries
(`IN (SELECT ...)`, correlated `EXISTS`, and column-to-column comparison with
`where_column`), distinct selection, inner/left/right/full joins, aggregate
projections, grouping, having, ordering, offset pagination, keyset (cursor)
pagination, multi-row inserts, and `ON CONFLICT` upserts. Update and delete
support the same predicates; updates also support atomic `increment` and
`decrement` expressions.

```rust
// IN (SELECT ...) and correlated EXISTS
let authors = Post::find()?.select(["user_id"])?.subquery()?;
User::find()?.filter(UserColumn::Id.in_subquery(authors)).all(&db).await?;

let has_c = QueryBuilder::from_table("posts")?
    .where_column("user_id", Comparison::Eq, "users", "id")?
    .where_eq("title", "C")?
    .subquery();
User::find()?.where_exists(has_c)?.all(&db).await?;

// Keyset pagination on a unique column
User::find()?.cursor_by("id").after(last_id).first(20).all(&db).await?;

// Upsert
User::insert_many(users)?
    .on_conflict(OnConflict::columns(["email"])?.update_columns(["name"])?)
    .exec(&db).await?;

// Aggregates and joins into a plain struct
#[derive(FromQueryResult)]
struct StatusCount { status: String, total: i64 }
User::find()?.select(["status"])?.count_as("id", "total")?.group_by(["status"])?
    .into_model::<StatusCount>()?.all(&db).await?;
```

`Cursor` orders by its columns and replaces any other ordering. `cursor_by(col)`
takes one unique indexed column; `cursor_by_columns(["created_at", "id"])` with
`after_values([..])` handles a repeating first column by expanding to
`a > x OR (a = x AND b > y)`, which every database accepts. All columns sort
the same direction and must not be `NULL`. `OnConflict` renders `ON CONFLICT` on
PostgreSQL and SQLite and `ON DUPLICATE KEY UPDATE` on MySQL and MariaDB.
`also_related::<R>(local, related)` left-joins another model and returns
`Vec<(M, Option<R>)>` from one query (one row per match, `None` when there is
none); `preload` stays the better choice for children, because it does not
repeat the parent. Other joined columns are read through `select_join_as` and a
`FromQueryResult` struct.

```rust
// Row locks inside a transaction
Book::query_on(&mut *trx)?.where_eq("id", id)?.lock_for_update().first().await?;
Job::query_on(&mut *trx)?.lock_for_update().skip_locked().first().await?;

// A derived table: FROM (SELECT ...) AS latest
let latest = QueryBuilder::from_table("posts")?
    .select(["user_id"])?.max_as("id", "newest")?.group_by(["user_id"])?
    .subquery();
QueryBuilder::from_subquery(latest, "latest")?
    .where_gt("newest", 10)?.into_model::<Newest>().all(&db).await?;

// Fixed SQL fragments with bound values
User::find()?.where_raw("LOWER(name) = ?", ["ada"])?
    .select_raw("LOWER(name)", "lower_name")?.order_by_raw("LOWER(name)", Order::Asc)
```

`lock_for_update`, `lock_for_share`, `skip_locked`, and `no_wait` add the lock
clause after `LIMIT` on PostgreSQL, MySQL, and MariaDB (`LOCK IN SHARE MODE` for
MariaDB's shared lock; `SKIP LOCKED` and `NOWAIT` need MariaDB 10.6). SQLite has
no row locks, so the request is left out there. A subquery does not carry its
lock.

The raw methods take `&'static str`. A literal in your source can be passed;
a `String` built from request data cannot, so user input cannot become SQL
text. Put values in `where_raw` bindings (`?` placeholders, no `NULL`
bindings, no `$n`). `select_raw` and `order_by_raw` take no bindings. Qualify
columns with their table name when the query has joins.

Derived tables use the alias as the table name for every column. Locking
clauses and raw fragments cover what the builder has no method for; for
anything else, raw SQL through `Database::execute` and `fetch_all` remains the
escape hatch.

### SQLite boolean migration note

New schema migrations render boolean columns as `INTEGER NOT NULL DEFAULT 0`
or `1` on SQLite. This is intentional: SQLx `AnyPool` decodes SQLite integer
booleans portably, while columns declared as `BOOLEAN` are not consistently
decodable through `Any`. Existing SQLite databases that declare `BOOLEAN`
must use an explicit table-rebuild migration before model hydration reads that
column through `try_get_bool`.

### Server integration validation

SQLite integration tests run in the standard suite. PostgreSQL and MySQL or
MariaDB should also be verified against real supported versions before a
release, including migration locks, transactional DDL behavior, `RETURNING`,
insert IDs, boolean decoding, and transaction rollback. Configure disposable
servers through `NAKARA_TEST_POSTGRES_URL` and `NAKARA_TEST_MYSQL_URL`; tests
must create isolated databases or tables and remove them afterward.
`crates/database/tests/server_integration.rs` runs the ORM scenario (save,
relations, counts, transactions) on SQLite always and on those servers when the
variables are set.

------------------------------------------------------------------------

## 3. Layered architecture

``` text
┌──────────────────────────────────────────────────────────┐
│                    Application Layer                     │
│       Services · Repositories · Controllers · Jobs       │
├──────────────────────────────────────────────────────────┤
│                    Public ORM API                        │
│ DB::table() · Model::query() · Relations · Pagination     │
├──────────────────────────────────────────────────────────┤
│                     ORM Core                              │
│ Model Metadata · Query Builder · Hydration · Scopes       │
│ Relation Loader · Result Mapping · Model Lifecycle        │
├────────────────────────────┬─────────────────────────────┤
│       Query Compiler       │       Execution Layer       │
│       SeaQuery             │       SQLx                   │
│ SQL + bind values          │ Pool · Executor · Rows       │
├────────────────────────────┴─────────────────────────────┤
│                   Database Connection                    │
│        Pool Registry · Transaction · Configuration       │
├──────────────────────────────────────────────────────────┤
│              PostgreSQL / MySQL / SQLite                 │
└──────────────────────────────────────────────────────────┘

Separate subsystem:
Migration API → Schema Builder → Migration Runner → SQLx
```

### Layer responsibilities

1.  **Application layer:** business rules; should not depend on SQLx row
    internals.
2.  **Public ORM API:** stable, ergonomic API exposed to framework
    users.
3.  **ORM core:** model metadata, query planning, relation loading,
    hydration.
4.  **Query compiler:** translates framework query state into SeaQuery
    statements.
5.  **Execution layer:** runs SQL through SQLx and maps driver errors.
6.  **Connection layer:** pool lifecycle, configuration, health checks,
    transactions.
7.  **Migration subsystem:** schema versioning and migration execution.

Keep the query compiler and executor behind internal traits. This allows
future driver or query-generation changes without rewriting model APIs.

------------------------------------------------------------------------

## 4. Suggested workspace and crate structure

Start as a Cargo workspace. The modules can initially be crates in one
repository; they do not need to be published to crates.io.

``` text
framework/
├── Cargo.toml
├── crates/
│   ├── database-core/
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── config.rs
│   │       ├── connection.rs
│   │       ├── manager.rs
│   │       ├── executor.rs
│   │       ├── transaction.rs
│   │       ├── error.rs
│   │       └── types.rs
│   │
│   ├── database-query/
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── builder.rs
│   │       ├── condition.rs
│   │       ├── expression.rs
│   │       ├── compiler.rs
│   │       ├── bindings.rs
│   │       └── raw.rs
│   │
│   ├── orm-core/
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── model.rs
│   │       ├── metadata.rs
│   │       ├── primary_key.rs
│   │       ├── hydration.rs
│   │       ├── lifecycle.rs
│   │       ├── scope.rs
│   │       └── error.rs
│   │
│   ├── orm-relations/
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── belongs_to.rs
│   │       ├── has_one.rs
│   │       ├── has_many.rs
│   │       ├── many_to_many.rs
│   │       └── eager_loading.rs
│   │
│   ├── orm-macros/
│   │   └── src/lib.rs
│   │
│   ├── database-migrations/
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── migration.rs
│   │       ├── runner.rs
│   │       ├── schema.rs
│   │       └── history.rs
│   │
│   └── database-paginate/
│       └── src/lib.rs
│
└── examples/
    └── blog/
```

### Dependency direction

``` text
database-core
    ↑
database-query
    ↑
orm-core
    ↑
orm-relations

orm-macros ─────→ orm-core (generated API contract)

database-migrations ─→ database-core + schema/query support
database-paginate ───→ database-query + database-core
```

Avoid circular crate dependencies. If shared types are needed, put them
in `database-core` or a small common crate. Keep `orm-core` independent
of Axum.

For an initial prototype, these modules may live in fewer crates. Split
them once boundaries and APIs stabilize.

------------------------------------------------------------------------

## 5. Public API design

The API below is illustrative. It defines the intended developer
experience; it is not built-in SeaQuery or SQLx syntax.

### 5.1 Query Builder

``` rust
let users = db
    .table("users")?
    .select(["id", "name", "email"])?
    .where_eq("status", "active")?
    .order_by_desc("created_at")?
    .limit(10)
    .get()
    .await?;
```

Chainable methods are defined once, as default methods of two traits:
`Conditions` (`where_*`, `filter`) and `QueryChain` (projection, joins,
grouping, ordering, limits). Every builder implements `Conditions`
(`QueryBuilder`, `UpdateBuilder`, `DeleteBuilder`, `ConditionBuilder`,
`ModelQuery`), so none of them repeats a method. Builders carry an `Executor`
(`Database`, `&Database`, or `&mut DatabaseTransaction`) or none at all
(`QueryBuilder<()>`, finished with `exec(&db)` or `into_model::<T>().all(&db)`).

Methods: `select`, `add_select`, `select_as`, `select_join_as`, aggregates
(`count_as`, `sum_as`, ...), `distinct`, `inner_join` / `left_join` /
`right_join` / `full_outer_join`, `group_by`, `having_compare`, `order_by*`,
`limit`, `offset`, `get`, `first`, `count`, `exists`, `to_sql`, and for
mutations `insert_into`, `update`, `delete_from`, `returning`, `on_conflict`.

Identifiers are validated, values are always bound, and `NULL` is written into
the statement instead of bound. Dynamic identifiers (table names, columns,
sort directions) must be validated or allow-listed by the caller.

### 5.2 Model API

``` rust
#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "users")]
struct User {
    id: i64,
    name: String,
    email: String,
}

let user = User::find()?.filter(UserColumn::Email.eq(email))?.one(&db).await?;
let mut user = user.ok_or(AppError::NotFound)?;
user.name = "New Name".to_string();
user.save_on(&db).await?;
```

See "Model fields", "Querying models", "Saving models", and "Dirty tracking,
merge, hooks, and helpers" above. In short: table, primary key, and typed
columns come from the derive; timestamps, soft deletes, dirty tracking, and
relation fields are opt-in field attributes; lifecycle hooks are an opt-in
`ModelHooks` implementation. There is no mass-assignment shortcut: `merge`
names columns explicitly and type-checks values.

### 5.3 Relations

``` rust
let users = User::query()?.preload(User::posts()).get().await?;
```

Relation types: `HasMany`, `HasOne`, `BelongsTo`, `ManyToMany`,
`HasManyThrough`, plus count loaders (`count_into`). They are declared as
functions on the model, not in the macro. Eager loading is batched: fetch the
parent rows, collect keys, fetch related rows with one `WHERE IN`, then
associate them. A parent with no related row gets an empty `Loaded` value, a
missing `BelongsTo` target gets `None`, and several parents that share one
target each receive a clone. Row order inside a relation follows the relation
query (add `constrain(|q| q.order_by_asc("id"))` for a stable order).

### 5.4 Transactions

``` rust
Db::transaction(|trx| Box::pin(async move {
    Db::update("accounts")?.decrement("balance", amount)?
        .where_eq("id", from_id)?.using(trx).execute().await?;
    Db::update("accounts")?.increment("balance", amount)?
        .where_eq("id", to_id)?.using(trx).execute().await?;
    Ok::<_, DatabaseError>(())
})).await?;
```

The closure returns a boxed `Send` future that may borrow only `trx`. This is
the shape that satisfies Rust's async borrowing rules and stays `Send` for
HTTP handlers; an `async` closure does not. `Db::begin()` with `commit()` and
`rollback()` is the alternative for code that borrows its environment.
A dropped, uncommitted transaction rolls back.

------------------------------------------------------------------------

## 6. Query Builder internal design

Do not execute SQL inside every fluent method. The builder should
accumulate a query description, then compile and execute it.

``` text
DB::table("users")
       │
       ▼
QueryBuilder state
  ├── table
  ├── selected columns
  ├── predicates
  ├── joins
  ├── ordering
  ├── grouping
  └── limit / offset
       │
       ▼
Query Compiler
       │
       ▼
SeaQuery statement + bound values
       │
       ▼
SQLx Executor
       │
       ▼
Rows / affected count
       │
       ▼
Hydration / result mapping
```

Recommended internal abstractions:

``` rust
trait QueryCompiler {
    // Convert framework query state into a compiled statement.
}

trait DatabaseExecutor {
    // Execute compiled statements and fetch results.
}

trait RowMapper<T> {
    // Convert a database row into T.
}
```

These are conceptual contracts. Exact trait signatures should be
designed after choosing supported query/result types; avoid making every
trait generic over too many lifetimes too early.

### Query value and identifier safety

Separate: - `Identifier`: table and column names. - `Value`: bindable
values. - `Expression`: SQL expressions. - `Condition`: boolean
predicate tree.

Never treat a user-provided string as a trusted SQL expression by
default. Provide an explicitly named raw-expression escape hatch and
document its risks.

------------------------------------------------------------------------

## 7. Model metadata and Rust type mapping

Rust does not provide general-purpose runtime reflection. Prefer
compile-time metadata generated by derive macros or explicit trait
implementations.

A model should expose metadata such as:

-   Table name.
-   Column names and Rust field mapping.
-   Primary key fields.
-   Optional timestamp columns.
-   Optional soft-delete column.
-   Relation definitions (when supported).

Use SQLx `FromRow` or custom row-mapping traits where appropriate. Do
not assume `serde` alone is a database mapper: serialization and
database decoding are different concerns.

### Type mapping strategy

Start with common types: - `i16`, `i32`, `i64` - `f32`, `f64` - `bool` -
`String` - `Option<T>` - `chrono` or `time` date/time types - UUID -
JSON / JSONB where supported - byte arrays

Define and test explicit behavior for nullable columns, missing columns,
enum mapping, decimal/numeric values, and database-specific types.

------------------------------------------------------------------------

## 8. Connection manager and configuration

Responsibilities:

-   Read typed database configuration.
-   Create and manage SQLx pools.
-   Support named connections (`default`, `analytics`, etc.).
-   Configure min/max connections, acquire timeout, idle timeout, and
    max lifetime.
-   Expose health checks and graceful pool shutdown.
-   Avoid creating a new pool per request.
-   Support application startup initialization and dependency injection.

Illustrative configuration:

``` toml
[database]
default = "postgres"

[database.connections.postgres]
driver = "postgres"
url = "${DATABASE_URL}"
max_connections = 20
min_connections = 2
acquire_timeout_seconds = 10
```

Resolve secrets through the framework's configuration/secrets system.
Never log credentials or full connection URLs.

------------------------------------------------------------------------

## 9. Migration subsystem

Migration should be a separate module from ORM model operations.

Responsibilities:

-   Create and maintain a migration history table.
-   Discover migrations in deterministic order.
-   Run pending migrations.
-   Roll back the latest migration or a specified number, where
    supported.
-   Track migration name, batch/version, and execution time.
-   Provide schema operations such as create table, add/drop column,
    indexes, and foreign keys.
-   Support raw SQL for database-specific migrations.
-   Define behavior for transactional DDL, which differs by database.

Illustrative migration:

``` rust
pub struct CreateUsers;

impl Migration for CreateUsers {
    async fn up(&self, schema: &mut SchemaBuilder) -> Result<()> {
        schema.create_table("users", |table| {
            table.id();
            table.string("name");
            table.string_unique("email");
            table.timestamps();
        }).await
    }

    async fn down(&self, schema: &mut SchemaBuilder) -> Result<()> {
        schema.drop_table("users").await
    }
}
```

This is a target API, not an existing SeaQuery interface. Migration
execution should use the same connection manager and dialect-aware
schema compiler.

------------------------------------------------------------------------

## 10. Pagination

Implement two forms:

### Offset pagination

-   `limit` and `offset`.
-   Total count query when requested.
-   Simple page metadata.
-   Suitable for admin tables and moderate-sized result sets.

### Cursor pagination

Implemented as `ModelQuery::cursor_by(column)` with `after`, `before`, `first`,
and `last`. It is keyset pagination on a single unique column, so tuple
comparisons (which databases render differently) are not needed. Composite
cursors are not supported; encode the key into one unique column instead.

-   Stable ordering is mandatory; the cursor sets it.
-   Require a unique column, usually the primary key.
-   Ascending (`first`) and descending (`last`, returned ascending) are explicit.

Do not run a count query automatically for every cursor page.

------------------------------------------------------------------------

## 11. Error handling

Create a framework-level error type that preserves the underlying SQLx
error as its source.

Suggested categories:

-   Connection
-   Pool timeout / pool closed
-   Query execution
-   Decode / type conversion
-   Constraint violation
-   Transaction
-   Migration
-   Not found (ORM-level result, not necessarily a database failure)
-   Invalid query / unsupported operation

Do not expose raw database errors or SQL parameters to end users. Log
safe diagnostic context; redact secrets and sensitive values.

------------------------------------------------------------------------

## 12. Security and correctness requirements

1.  Bind all values; never concatenate user values into SQL.
2.  Validate or allow-list dynamic identifiers and sort directions.
3.  Make raw SQL APIs explicit and clearly marked as trusted SQL.
4.  Apply authorization and tenant filtering in the application/domain
    layer; do not assume ORM scopes are a security boundary.
5.  Use transactions for multi-step operations that must be atomic.
6.  Define isolation-level behavior and document database differences.
7.  Avoid implicit lazy loading that can cause hidden queries.
8.  Provide query logging with configurable redaction.
9.  Ensure migrations are serialized or protected against concurrent
    runners.
10. Test SQL generation and execution against real supported database
    versions.

------------------------------------------------------------------------

## 13. Performance principles

-   Reuse SQLx pools.
-   Prefer compile-once query construction per execution, not repeated
    unnecessary compilation.
-   Use bind parameters to enable database statement planning/caching
    where supported.
-   Batch relationship loading.
-   Avoid unnecessary row cloning and intermediate allocations.
-   Support selecting only required columns.
-   Keep model hooks and lifecycle behavior opt-in.
-   Provide raw SQL escape hatches for performance-critical queries.
-   Benchmark against SQLx raw queries and SeaORM for representative
    workloads.

An ORM adds some abstraction cost, but query execution, network latency,
database planning, and row decoding often dominate. Measure before
optimizing. Do not promise zero overhead.

------------------------------------------------------------------------

## 14. Testing strategy

### Unit tests

-   Query builder state and condition grouping.
-   SQL compilation per dialect.
-   Identifier validation.
-   Metadata and derive macro behavior.
-   Hydration and type conversion.
-   Pagination cursor encoding.

### Integration tests

Run against actual PostgreSQL first: - CRUD. - Null and JSON values. -
Joins and aggregates. - Transactions and rollback. - Constraints and
foreign keys. - Relations and eager loading. - Migration up/down. - Pool
exhaustion and timeout behavior.

Add MySQL and SQLite test jobs only when those drivers are officially
supported.

### Performance tests

Compare: 1. SQLx raw query. 2. SeaQuery + SQLx. 3. Custom Query
Builder + SQLx. 4. Custom Model API + relation loading.

Measure throughput, latency percentiles, allocations, query count, and
memory usage.

------------------------------------------------------------------------

## 15. Development roadmap

### Phase 1 --- Database foundation

-   Workspace and crate boundaries.
-   SQLx pool and configuration.
-   Connection manager.
-   Query execution and error mapping.
-   PostgreSQL integration tests.

**Deliverable:** application can connect and execute parameterized SQL.

### Phase 2 --- Query Builder

-   Query state representation.
-   SeaQuery compiler.
-   SELECT / INSERT / UPDATE / DELETE.
-   Predicates, joins, ordering, grouping, pagination primitives.
-   SQL inspection and tests.

**Deliverable:** Knex-like `DB::table()` API.

### Phase 3 --- ORM model core

-   Model trait and metadata.
-   Derive macro or explicit mapping.
-   CRUD and primary-key handling.
-   Row hydration.
-   Timestamps.

**Deliverable:** model-based CRUD.

### Phase 4 --- Relations

-   BelongsTo, HasOne, HasMany.
-   ManyToMany.
-   Eager loading and batch association.
-   Query-count tests to detect N+1 regressions.

**Deliverable:** practical relational ORM.

### Phase 5 --- Transactions and migrations

-   Transaction API.
-   Schema builder.
-   Migration registry and history.
-   CLI integration (`make:migration`, `migrate`, `rollback`).

**Deliverable:** production development workflow.

### Phase 6 --- Advanced features

-   Soft deletes.
-   Global/local scopes.
-   Cursor pagination.
-   Multiple named connections.
-   Hooks, events, and optional features.
-   MySQL / SQLite support.

**Deliverable:** stable framework database subsystem.

------------------------------------------------------------------------

## 16. Cargo feature strategy

Keep optional capabilities behind features. Exact dependency feature
names should be checked against the selected crate versions.

Illustrative feature layout:

``` toml
[features]
default = ["postgres", "query-builder", "orm"]

postgres = ["sqlx/postgres"]
mysql = ["sqlx/mysql"]
sqlite = ["sqlx/sqlite"]

query-builder = ["dep:sea-query"]
orm = ["query-builder"]
relations = ["orm"]
macros = ["dep:orm-macros"]
migrations = ["dep:database-migrations"]
pagination = []
json = []
```

Avoid enabling every SQLx database and every optional dependency by
default. The application should compile only the drivers and ORM
features it uses.

------------------------------------------------------------------------

## 17. Key architecture decisions

  -----------------------------------------------------------------------
  Decision                            Recommendation
  ----------------------------------- -----------------------------------
  SQL generation                      SeaQuery

  Query execution                     SQLx

  ORM implementation                  Custom

  First database                      PostgreSQL

  Public query API                    Fluent
                                      builder

  Model mapping                       Derive macro + explicit trait
                                      contract

  Relationship loading                Explicit eager loading, batched
                                      queries

  Transactions                        Explicit transaction handle first

  Migrations                          Separate subsystem

  Runtime reflection                  Avoid

  Raw SQL                             Supported escape hatch

  Framework integration               Optional adapter; database core
                                      stays independent of Axum
  -----------------------------------------------------------------------

## 18. Definition of a production-ready first release

The first stable release should not be judged by the number of ORM
features. It should meet these criteria:

-   Parameterized queries by default.
-   Correct SQL generation for PostgreSQL.
-   Reliable pool lifecycle and transaction behavior.
-   Predictable error mapping.
-   Correct nullable/type decoding.
-   No hidden N+1 behavior in documented relation APIs.
-   Reproducible migrations with safe concurrency behavior.
-   Integration tests against real PostgreSQL.
-   Documented raw SQL escape hatches.
-   Benchmarks against SQLx baseline.
-   Clear compatibility policy for SQLx, SeaQuery, and database
    versions.

------------------------------------------------------------------------

## Final recommendation

Build the system in this order:

**SQLx connection/execution → SeaQuery compiler → custom Query Builder →
Model/Hydration → Relations → Transactions/Migrations → advanced ORM
features.**

Keep SeaQuery and SQLx as replaceable implementation dependencies behind
your own internal contracts, but do not over-abstract before there is a
second real backend or driver requirement.

This gives the framework control over its developer experience without
taking on the unnecessary burden of writing a SQL engine or database
driver from scratch.
