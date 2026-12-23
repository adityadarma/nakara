# nakara-database

SQLx and SeaQuery database configuration, query building, models, and migrations for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::database`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add database --driver database=sqlite
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["database", "database-sqlite"] }
```

## What it provides

- SQLite, PostgreSQL, and MySQL/MariaDB through the `database-sqlite`, `database-postgres`, and `database-mysql` features. `database` alone has no driver.
- Named connections, pool settings, and transactions.
- A query builder with `where_*` conditions, joins, grouping, and pagination.
- Models with `#[derive(Model)]`, relationships, and typed create and update inputs.
- Migrations with a schema builder, migration locks, and seeders, plus the `migrate` and `make:*` commands.

## Documentation

- [Getting Started](https://adityadarma.github.io/nakara/database/getting-started/)
- [Query Builder](https://adityadarma.github.io/nakara/database/query-builder/)
- [Models](https://adityadarma.github.io/nakara/database/models/)
- [Relationships](https://adityadarma.github.io/nakara/database/relationships/)
- [Migrations and Seeders](https://adityadarma.github.io/nakara/database/migrations/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
