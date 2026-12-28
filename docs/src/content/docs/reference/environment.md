---
title: Environment variables
description: Every environment variable read by the config files that nakara new and nakara add generate, with types, defaults, and purpose.
---

The config files in `src/config/` read environment variables with `nakara::core::env`. This page lists every variable those generated files read. A variable belongs to a package, so it only appears in your project when that package (and, for driver settings, that driver) is installed.

## How values are loaded

- `Application::builder().build()` loads a `.env` file from the working directory with `dotenvy`. A missing `.env` is not an error.
- Variables already set in the process environment win over `.env`. In production, set real environment variables and do not ship a `.env` file.
- `nakara new` writes `.env.example`, and `nakara add` appends the lines of each package it installs. Copy it to `.env` for local development: `cp .env.example .env`.
- A config loader runs the first time the config is used, then the config is validated. A worker therefore never reads the variables that only the HTTP server uses.

## Unset, empty, and invalid values

- **Unset:** the framework default in the tables below applies.
- **Empty (`KEY=`):** counts as a value, not as unset. An empty host or bucket name is rejected. Delete the line to get the default.
- **Invalid:** a value that does not parse (for example `HTTP_PORT=abc`) is reported when the config is validated. The error names the variable and never includes its value, for example `HTTP_PORT is invalid: invalid digit found in string`. A value that is not valid UTF-8 gives `<NAME> must contain valid UTF-8`.
- **Booleans** accept only `true` and `false`. **Durations** are whole seconds.

## Default drivers

Several packages write their selector variable as `env::string("CACHE_STORE").default("<name>")`. The CLI fills in `<name>` when it writes the file. It picks the first chosen driver in the package's `default_order`, then the package's `default_driver` if you chose it, then the first chosen driver in name order. If you chose no driver, it uses `default_driver`. The "Default" column below shows the value for a project created without `--driver`.

## Application

Always present (`src/config/app.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `APP_KEY` | string, at least 32 bytes | none | Secret for encryption (`crypt`) and the `cookie` session driver. An unset key is accepted until a service needs it. Never commit it. |
| `APP_TIMEZONE` | IANA name, for example `Asia/Jakarta` | `UTC` | Default timezone for services that work in local time, including log timestamps and the scheduler. |

:::caution
The `APP_KEY` placeholder in `.env.example` is long enough to pass validation. Replace it with a random value before you deploy, for example the output of `openssl rand -base64 48 | tr -d '\n'`.
:::

## HTTP server

Package `http` (`src/config/server.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `HTTP_HOST` | host name or IP | `127.0.0.1` | Address the server binds to. Use `0.0.0.0` in a container. |
| `HTTP_PORT` | `u16` | `3000` | Port the server listens on. |

## Logging

Package `logging`, optional (`src/config/logging.rs`). See [Logging](/basics/logging/).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `LOG_LEVEL` | level plus optional per-target directives | `info` | `tracing` filter, for example `info,nakara_database=warn`. Use `warn`, not `warning`. |
| `LOG_FORMAT` | `compact`, `pretty`, `json` | `compact` | Output format. |
| `LOG_COLOR` | `auto`, `always`, `never` | `auto` | `auto` colors output when stdout is a terminal and `NO_COLOR` is not set. `json` is never colored. |

## Database

Package `database` (`src/config/database.rs`). Every connection reads the same `DB_*` variables, and `DB_CONNECTION` selects the connection in use.

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `DB_CONNECTION` | `sqlite`, `pgsql`, `mysql`, `mariadb` | `sqlite` | Default connection. The values are connection names, so the `postgres` driver is `pgsql`. |
| `DB_HOST` | host | `127.0.0.1` | Server host (PostgreSQL, MySQL, MariaDB). |
| `DB_PORT` | `u16` | `5432` for PostgreSQL, `3306` for MySQL and MariaDB | Server port. |
| `DB_USERNAME` | string | none, required for servers | Database user. |
| `DB_PASSWORD` | string | none | Database password. |
| `DB_DATABASE` | string | `app.db` for SQLite, required for servers | Database name, or the file path for SQLite. |
| `DB_SSL_MODE` | `disable`, `prefer`, `require`, `verify-ca`, `verify-full` | driver default | TLS mode. Only the `postgres` driver's generated config reads it. |
| `DB_MAX_CONNECTIONS` | `u32` | `10` | Largest pool size. |
| `DB_MIN_CONNECTIONS` | `u32` | `0` | Connections kept open while idle. |
| `DB_ACQUIRE_TIMEOUT` | seconds, greater than 0 | `30` | Wait for a free connection before the query fails. |
| `DB_IDLE_TIMEOUT` | seconds | `600` | Unused connections close after this. `0` turns the limit off. |
| `DB_MAX_LIFETIME` | seconds | `1800` | Connections are replaced after this, however busy. `0` turns the limit off. |

The `.env.example` lines depend on the driver: `DB_DATABASE=app.db` for SQLite, and `DB_HOST`, `DB_PORT`, `DB_USERNAME`, `DB_PASSWORD`, and `DB_DATABASE` for the server drivers.

## Redis

Package `redis` (`src/config/redis.rs`). The generated config has one connection, `default`, which the Redis drivers of cache, session, queue, and schedule use.

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `REDIS_HOST` | host | `127.0.0.1` | Server host. |
| `REDIS_PORT` | `u16` | `6379` | Server port. |
| `REDIS_USERNAME` | string | none | ACL user. Requires `REDIS_PASSWORD`. |
| `REDIS_PASSWORD` | string | none | Password. |
| `REDIS_DB` | `u32` | `0` | Database index. |

## Cache

Package `cache` (`src/config/cache.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `CACHE_STORE` | `array`, `file`, `database`, `redis` | `array` | Default store. |
| `CACHE_PATH` | path | `storage/cache` | Directory of the `file` store. |
| `CACHE_TABLE` | table name | `cache` | Table of the `database` store. |
| `CACHE_PREFIX` | string | `nakara_cache:` | Key prefix of the `redis` store. |

## Session

Package `session` (`src/config/session.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `SESSION_DRIVER` | `array`, `file`, `cookie`, `database`, `redis` | `array` | Driver in use. |
| `SESSION_LIFETIME` | seconds, greater than 0, at most 400 days | `7200` | Idle lifetime: a session expires this long after its last write. |
| `SESSION_SECURE` | `true`, `false` | `true` | Sends the cookie over HTTPS only. `.env.example` sets it to `false` for local HTTP. |
| `SESSION_TABLE` | table name | `sessions` | Table of the `database` driver. |
| `SESSION_PREFIX` | string | `nakara_session:` | Key prefix of the `redis` driver. |

The `file` driver reads no variables. It stores sessions in `storage/sessions`. The `cookie` driver encrypts the session with a key derived from `APP_KEY`.

## Authentication

Package `authentication` (`src/config/auth.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `AUTH_GUARD` | guard name: `web`, `api`, `basic` | `web` if the `session` driver is chosen, else `api` if `token` is chosen, else `basic` | Default guard. A project created without `--driver authentication=...` gets `api`. |
| `AUTH_TOKEN_PREFIX` | string | none | Prefix of issued tokens, such as `nkt_`. Changing it invalidates every existing token. |
| `AUTH_TOKEN_EXPIRY` | seconds, or `never` | `never` | Token lifetime. `never` keeps tokens until they are revoked. |

## Hashing

Package `hash` (`src/config/hash.rs`). Hashes made by another driver still verify.

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `HASH_DRIVER` | `argon2id`, `bcrypt`, `scrypt` | `argon2id` | Driver for new hashes. |
| `HASH_MEMORY_KIB` | `8192` to `262144` | `19456` | Argon2id memory cost. |
| `HASH_ITERATIONS` | `1` to `10` | `2` | Argon2id time cost. |
| `HASH_PARALLELISM` | `1` to `8` | `1` | Argon2id lanes. |
| `HASH_BCRYPT_COST` | `10` to `14` | `12` | bcrypt cost. |
| `HASH_SCRYPT_LOG_N` | `14` to `18` | `17` | scrypt log2 of N. Memory must stay at or below 256 MiB. |
| `HASH_SCRYPT_R` | `1` to `16` | `8` | scrypt block size. |
| `HASH_SCRYPT_P` | `1` to `4` | `1` | scrypt parallelism. |

## Queue

Package `queue` (`src/config/queue.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `QUEUE_CONNECTION` | `sync`, `database`, `redis` | `sync` | Default connection. |
| `QUEUE_JOB_TIMEOUT` | seconds | `60` | Longest run time of one job. |
| `QUEUE_TABLE` | table name | `jobs` | Table of the `database` driver. |
| `QUEUE_NAMESPACE` | string | `nakara` | Key namespace of the `redis` driver. |

## Scheduling

Package `schedule` (`src/config/schedule.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `SCHEDULE_STORE` | `array`, `redis` | `array` | Store for overlap leases and occurrence claims. Use `redis` when more than one scheduler runs. |
| `SCHEDULE_NAMESPACE` | string | `nakara_schedule` | Key namespace of the `redis` store. |

## Mail

Package `mail` (`src/config/mail.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `MAIL_MAILER` | `log`, `array`, `fail`, `smtp`, `sendmail` | `log` | Default mailer. |
| `MAIL_HOST` | host | `localhost` | SMTP server. |
| `MAIL_PORT` | `u16` | `587` for `starttls`, `465` for `tls`, `25` for `none` | SMTP port. |
| `MAIL_USERNAME` | string | none | SMTP user. |
| `MAIL_PASSWORD` | string | none | SMTP password. |
| `MAIL_ENCRYPTION` | `starttls`, `tls`, `none` | `starttls` | SMTP transport security. |
| `MAIL_SENDMAIL_COMMAND` | path | `/usr/sbin/sendmail` | Program run by the `sendmail` mailer. |

## Storage

Package `storage` (`src/config/storage.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `STORAGE_DISK` | `local`, `s3` | `local` | Default disk. |
| `STORAGE_LOCAL_ROOT` | path | `storage/app` | Root directory of the `local` disk. |
| `STORAGE_LOCAL_URL` | URL or root-relative path | none | Public base URL for `url()`, such as `/storage`. Serving the files is up to the application. |
| `AWS_BUCKET` | bucket name | none, required | Bucket of the `s3` disk. |
| `AWS_DEFAULT_REGION` | region | AWS provider chain | Bucket region. |
| `AWS_ENDPOINT` | `http` or `https` URL | AWS | Endpoint of an S3-compatible service. It may not contain credentials, a query, or a fragment. |
| `AWS_URL` | URL | none | Public base URL for `url()`, for example a CDN. The disk prefix is appended. |
| `AWS_PREFIX` | path | none | Key prefix that isolates the disk inside the bucket. |
| `AWS_USE_PATH_STYLE_ENDPOINT` | `true`, `false` | `true` when `AWS_ENDPOINT` is set, else `false` | Path-style addressing. |
| `AWS_ACCESS_KEY_ID` | string | AWS provider chain | Access key. Set it together with `AWS_SECRET_ACCESS_KEY`, or leave both unset. |
| `AWS_SECRET_ACCESS_KEY` | string | AWS provider chain | Secret key. |
| `AWS_SESSION_TOKEN` | string | none | Temporary session token. |

:::note
The `s3` driver adds `AWS_BUCKET=`, `AWS_ACCESS_KEY_ID=`, and `AWS_SECRET_ACCESS_KEY=` to `.env.example` with empty values. Empty values are rejected once the `s3` disk is used, so fill them in or delete the lines.
:::

## Views

Package `view` (`src/config/view.rs`).

| Variable | Type | Default | Purpose |
| --- | --- | --- | --- |
| `VIEW_PATH` | path | `views` | Template directory. |
| `VIEW_EXTENSION` | string | `html` | Template file extension. |

The `crypt` package reads no variables of its own. It uses `APP_KEY`.

## Your own variables

Read your own settings the same way in a config file of your own:

```rust
use nakara::core::Configuration;
use nakara::core::env::{self, EnvError};

pub struct BillingConfig {
    pub api_key: String,
    pub retries: u32,
    pub webhook_url: Option<String>,
}

impl Configuration for BillingConfig {}

pub fn billing() -> Result<BillingConfig, EnvError> {
    Ok(BillingConfig {
        api_key: env::required("BILLING_API_KEY")?,
        retries: env::parse("BILLING_RETRIES").default(3)?,
        webhook_url: env::optional("BILLING_WEBHOOK_URL")?,
    })
}
```

`env::string` and `env::parse` end with `.required()`, `.optional()`, or `.default(value)`. They can also convert into a `Setting<T>` with `.into()`, which leaves the default to the framework. See [Configuration](/getting-started/configuration/).
