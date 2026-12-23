---
title: Cache
description: Named cache stores (array, file, database, redis), their configuration, the Cache API, and maintenance commands.
---

The `nakara-cache` package stores bytes under string keys with a time to live. An application configures named stores and picks a default. Code reads and writes through the `Cache` trait, so the same code works with every store.

## Installing

Add the package and choose one or more stores:

```bash
nakara new blog --with cache --driver cache=file --driver cache=redis
# or, in an existing project
nakara add cache --driver cache=database
```

Without a `--driver`, the CLI installs the `array` store. The CLI writes `src/config/cache.rs`, registers `CacheProvider` in `src/providers/mod.rs`, and adds `CACHE_STORE` to `.env.example`.

| Store | Kind | Facade features | Storage |
| --- | --- | --- | --- |
| `array` | `CacheStoreConfig::Memory` | `cache` | In-process map. Each process has its own entries, and a restart loses them. |
| `file` | `CacheStoreConfig::File` | `cache` | One file per key in a directory. The file name is the SHA-256 hash of the key. |
| `database` | `CacheStoreConfig::Database` | `cache`, `database` | One row per key in a table of the application database. |
| `redis` | `CacheStoreConfig::Redis` | `cache`, `redis` | Keys in a Redis database, under a prefix. |

## Configuration

`src/config/cache.rs` returns a `CacheConfig` struct literal. With all four stores it looks like this:

```rust
use nakara::cache::CacheConfig;
use nakara::core::env::{self, EnvError};

pub fn cache() -> Result<CacheConfig, EnvError> {
    Ok(CacheConfig {
        default: env::string("CACHE_STORE").default("array").into(),
        stores: [
            ("array".into(), nakara::cache::CacheStoreConfig::Memory),
            (
                "database".into(),
                nakara::cache::CacheStoreConfig::Database(nakara::cache::DatabaseStoreConfig {
                    table: env::string("CACHE_TABLE").into(),
                    ..Default::default()
                }),
            ),
            (
                "file".into(),
                nakara::cache::CacheStoreConfig::File(nakara::cache::FileStoreConfig {
                    path: env::string("CACHE_PATH").into(),
                }),
            ),
            (
                "redis".into(),
                nakara::cache::CacheStoreConfig::Redis(nakara::cache::RedisStoreConfig {
                    prefix: env::string("CACHE_PREFIX").into(),
                    ..Default::default()
                }),
            ),
        ]
        .into(),
    })
}
```

The default in `.default(..)` is the store chosen when the project was created. `default` must name one of `stores`, and store names use 1 to 32 characters of `a-z`, `0-9`, or `_`. The config is checked when the application starts. There is no fallback, so a missing or unknown default store stops startup with an error.

### Environment variables

| Variable | Store | Default | Meaning |
| --- | --- | --- | --- |
| `CACHE_STORE` | all | the store chosen at `nakara new` | Name of the default store. |
| `CACHE_PATH` | `file` | `storage/cache` | Directory of the cache files. |
| `CACHE_TABLE` | `database` | `cache` | Table name. A plain identifier: `a-z`, `0-9`, `_`, not starting with a digit. |
| `CACHE_PREFIX` | `redis` | `nakara_cache:` | Key prefix, so the cache can share a Redis database with other data. Printable ASCII without spaces. |

### Store settings

| Struct | Field | Unset means |
| --- | --- | --- |
| `FileStoreConfig` | `path` | `storage/cache` |
| `DatabaseStoreConfig` | `connection` | The default database connection |
| | `table` | `cache` |
| `RedisStoreConfig` | `connection` | The default Redis connection |
| | `prefix` | `nakara_cache:` |

`connection` names a connection from `src/config/database.rs` or `src/config/redis.rs`. See [Redis](/digging-deeper/redis/) for named Redis connections.

### The database store

The `database` store needs its table. Create the migration with the database package's generator, then migrate:

```bash
cargo run -- make:cache-table          # table `cache`
cargo run -- make:cache-table app_cache
cargo run -- migrate
```

The table has `key` (`CHAR(64)`, the SHA-256 hex of the cache key), `value` (`TEXT`, base64), and `expires_at` (`BIGINT`, Unix milliseconds). The table belongs to the store: `cache:clear` removes every row in it.

`nakara-cache` does not depend on `nakara-database`. The store calls the `CacheDatabase` trait, which it looks up in the container as `CacheDatabaseService`. When the facade features `cache` and `database` are both on, `DatabaseProvider` binds the SQL implementation. An application that uses another database library binds its own `CacheDatabaseService`.

## Using the cache

`CacheProvider` binds two values in every execution mode (HTTP, worker, scheduler, console):

- `CacheManager`, which holds every store by name;
- the default store as `Arc<dyn Cache>`.

The `Cache` trait works with bytes:

| Method | Result |
| --- | --- |
| `get(key)` | `Option<Vec<u8>>`. `None` when the key is missing or expired. |
| `set(key, value, ttl)` | Stores `value` for `ttl` (a `Duration`). |
| `delete(key)` | Removes the key. A missing key is not an error. |
| `clear()` | Removes every entry of this store and returns how many. Optional. |
| `prune()` | Removes expired entries that are still stored and returns how many. Optional. |

For typed values use the free functions `get_json` and `set_json`, which serialize with `serde_json`:

```rust
use std::time::Duration;

use nakara::cache::{CacheManager, get_json, set_json};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Stats {
    posts: u64,
}

async fn stats(manager: &CacheManager) -> anyhow::Result<Stats> {
    let cache = manager.default_store();
    if let Some(stats) = get_json::<Stats>(cache.as_ref(), "stats").await? {
        return Ok(stats);
    }
    let stats = Stats { posts: 42 };
    set_json(cache.as_ref(), "stats", &stats, Duration::from_secs(300)).await?;
    Ok(stats)
}
```

To use a store other than the default, ask the manager by name:

```rust
let redis = manager.store("redis")?;
redis.delete("stats").await?;
```

`CacheManager::store(name)` returns `NamedResourceError::NotDefined` for an unknown name. `CacheManager::get(name)` returns an `Option` instead.

## Maintenance commands

`CacheProvider` adds two console commands. Without a store name they use the default store.

```bash
cargo run -- cache:clear [store]   # remove every entry of the store
cargo run -- cache:prune [store]   # remove expired entries
```

These commands start only the `cache` provider and the providers it depends on. When the `redis` feature is installed, the CLI writes `CacheProvider::new().depends_on(&["redis"])`, so the Redis connections are available to the command.

| Store | `cache:clear` | `cache:prune` |
| --- | --- | --- |
| `file` | Deletes the store's entry files and temporary files. The directory itself and files the store did not write stay. | Deletes expired and unreadable entries, and temporary files that a stopped writer left behind. |
| `database` | Deletes every row of the store's table. | Deletes rows whose `expires_at` has passed. |
| `redis` | Runs `SCAN MATCH <prefix>*` and `UNLINK` on the store's connection. It never runs `FLUSHDB`, so other prefixes and data stay. | Not supported, because Redis expires keys itself. |
| `array` | The command prints that the entries live in each process's memory and that you must restart those processes. | Same as `clear`. |

When a store does not implement `clear` or `prune`, the trait method fails with the `Unsupported` error and the command prints it, for example:

```text
store `redis`: prune is not supported: Redis removes expired keys itself
```

In code, detect it with `error.downcast_ref::<nakara::cache::Unsupported>()`.

## Custom stores

Implement `Cache` for another backend and register a factory for its kind. Name the kind in the config with `CacheStoreConfig::Custom`:

```rust
// src/providers/mod.rs
CacheProvider::new().extend("memcached", |ctx| {
    Ok(Arc::new(Memcached::new(ctx.name())) as Arc<dyn Cache>)
})

// src/config/cache.rs
("sessions".into(), CacheStoreConfig::Custom("memcached".into())),
```

A custom kind must be a valid name other than `array`, `database`, `file`, or `redis`. The factory receives a `StoreContext` with `name()`, `config()`, `container()`, and `app_config::<T>()` for typed settings that the application loads itself.
