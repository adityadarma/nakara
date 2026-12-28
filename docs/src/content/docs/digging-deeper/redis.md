---
title: Redis
description: Redis connections for cache, queue, session, and scheduler stores, configured with RedisConfig.
---

The `nakara-redis` package opens Redis connections and puts their clients in the container. The cache, queue, session, and scheduler packages find those clients there when one of their Redis drivers is used.

## Installing

```bash
nakara add redis
```

Choosing a Redis driver of another package, such as `--driver cache=redis`, also enables the `redis` feature. The CLI writes `src/config/redis.rs`, registers `RedisProvider` in `src/providers/mod.rs`, and adds these lines to `.env.example`:

```bash
REDIS_HOST=127.0.0.1
REDIS_PORT=6379
```

## The default connection

Without `src/config/redis.rs`, `RedisProvider` uses one connection named `default` at `127.0.0.1:6379`, database 0. Add the file to read the host, password, or more connections from the environment.

`src/config/redis.rs` returns a `RedisConfig` struct literal with one connection named `default`:

```rust
use nakara::core::env::{self, EnvError};
use nakara::redis::{RedisConfig, RedisConnectionConfig};

pub fn redis() -> Result<RedisConfig, EnvError> {
    Ok(RedisConfig {
        default: "default".to_owned().into(),
        connections: [(
            "default".into(),
            RedisConnectionConfig {
                host: env::string("REDIS_HOST").into(),
                port: env::parse("REDIS_PORT").into(),
                username: env::string("REDIS_USERNAME").into(),
                password: env::string("REDIS_PASSWORD").into(),
                database: env::parse("REDIS_DB").into(),
                ..Default::default()
            },
        )]
        .into(),
    })
}
```

| Variable | Default | Meaning |
| --- | --- | --- |
| `REDIS_HOST` | `127.0.0.1` | Host name or IP address. |
| `REDIS_PORT` | `6379` | Port, 1 to 65535. |
| `REDIS_USERNAME` | unset | Redis 6 ACL user. Needs `REDIS_PASSWORD`. |
| `REDIS_PASSWORD` | unset | Password. Can be used without a username. |
| `REDIS_DB` | `0` | Logical database number. |

Every value has a default, so a connection is always complete. The config is checked when the application starts. Connection names use 1 to 32 characters of `a-z`, `0-9`, or `_`, and `default` must name one of `connections`.

## URL or separate fields

A `RedisConnectionConfig` takes either a `url` or the separate fields (`host`, `port`, `username`, `password`, `database`), never both. The URL must start with `redis://`, or `rediss://` for TLS. To connect with a URL, replace the separate fields:

```rust
RedisConnectionConfig {
    url: env::string("REDIS_URL").into(),
    ..Default::default()
}
```

```bash
REDIS_URL=rediss://default:secret@cache.example.com:6380/0
```

Setting a URL and any separate field fails startup with:

```text
redis: connection `default`: url cannot be combined with host, port, username, password, or database
```

With separate fields, the username and password are percent-encoded when the client URL is built, so they can contain any characters. `Debug` output of the config hides the URL and the password, and errors never contain them.

## Adding named connections

The CLI writes only the `default` connection. Add more connections by hand, for example to keep the cache in its own Redis database:

```rust
use nakara::core::env::{self, EnvError};
use nakara::redis::{RedisConfig, RedisConnectionConfig};

pub fn redis() -> Result<RedisConfig, EnvError> {
    Ok(RedisConfig {
        default: "default".to_owned().into(),
        connections: [
            (
                "default".into(),
                RedisConnectionConfig {
                    host: env::string("REDIS_HOST").into(),
                    port: env::parse("REDIS_PORT").into(),
                    password: env::string("REDIS_PASSWORD").into(),
                    database: env::parse("REDIS_DB").into(),
                    ..Default::default()
                },
            ),
            (
                "cache".into(),
                RedisConnectionConfig {
                    host: env::string("REDIS_HOST").into(),
                    port: env::parse("REDIS_PORT").into(),
                    password: env::string("REDIS_PASSWORD").into(),
                    database: nakara::core::Setting::Value(1),
                    ..Default::default()
                },
            ),
        ]
        .into(),
    })
}
```

Then point the service at it with its `connection` field:

```rust
// src/config/cache.rs
nakara::cache::CacheStoreConfig::Redis(nakara::cache::RedisStoreConfig {
    connection: "cache".to_owned().into(),
    prefix: env::string("CACHE_PREFIX").into(),
})
```

## Services that use Redis

Each of these drivers has a `connection` field. When it is unset, the driver uses the default connection.

| Service | Driver config | Other Redis settings |
| --- | --- | --- |
| [Cache](/digging-deeper/cache/) | `RedisStoreConfig::connection` | `prefix` (`CACHE_PREFIX`, default `nakara_cache:`) |
| [Queues](/digging-deeper/queues/) | `RedisQueueConfig::connection` | `namespace` (`QUEUE_NAMESPACE`, default `nakara`) |
| [Sessions](/security/sessions/) | `session::RedisDriverConfig::connection` | `prefix` (`SESSION_PREFIX`, default `nakara_session:`) |
| [Scheduling](/digging-deeper/scheduling/) | `RedisScheduleStoreConfig::connection` | `namespace` (`SCHEDULE_NAMESPACE`, default `nakara_schedule`) |

The prefixes and namespaces keep each service's keys apart, so all four can share one Redis database. The cache store's `cache:clear` deletes only keys under its own prefix and never runs `FLUSHDB`.

A driver whose connection is missing fails startup. For a named connection, the error looks like this:

```text
needs the redis connection `cache`; add it to the redis config
```

## How the clients are bound

`RedisProvider` runs in every execution mode (HTTP, console, worker, scheduler). In its `init` step, before other providers register, it builds one `redis::Client` per connection and binds:

- the default connection's client as the unnamed `redis::Client`;
- every client under its connection name, which you read with `container.get_named::<redis::Client>("cache")`;
- `RedisConnections`, with all clients by name.

Building a client only parses the settings. Nothing connects until the first command, so an unreachable Redis fails the operation that needs it, not process startup. To check connectivity, for example in a health check, call `RedisConnections::ping`:

```rust
use nakara::redis::RedisConnections;

let connections = container.resolve::<RedisConnections>()?;
connections.ping("default").await.map_err(anyhow::Error::msg)?;
```

`RedisConnections::connection(name)` returns the client or a `NamedResourceError::NotDefined`. `default_client()` returns the default one, and `names()` lists every connection.

### Using a client directly

The package re-exports the `redis` crate as `nakara::redis::redis`:

```rust
use nakara::redis::redis::{self, AsyncCommands};

let client = container.resolve::<redis::Client>()?;
let mut connection = client.get_multiplexed_async_connection().await?;
let _: () = connection.set_ex("greeting", "hello", 60).await?;
```

### Dependencies between providers

Cache, queue, session, and scheduler commands such as `cache:clear` start only their own provider and the providers it depends on. When the `redis` feature is installed, the CLI writes `.depends_on(&[..])` with `"redis"` on those providers, for example `CacheProvider::new().depends_on(&["redis"])`. Keep it there if you edit `src/providers/mod.rs` by hand, so the commands find the clients.

## Without nakara-redis

`nakara-cache`, `nakara-queue`, `nakara-session`, and `nakara-schedule` do not depend on `nakara-redis`. Their Redis drivers use the `redis` library and look up a `redis::Client` in the container. An application can bind its own clients instead of using `RedisProvider`. Bind the default client unnamed and other clients by name, and those drivers work the same way.
