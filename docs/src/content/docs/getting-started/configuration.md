---
title: Configuration
description: How src/config/ reads environment variables into typed config structs, and how the framework loads and validates them.
---

Configuration in Nakara is Rust code. Each service has one file in `src/config/` with a function that reads environment variables and returns a typed struct. The framework fills in defaults, validates the values, and hands the struct to the service that needs it.

## The config registry

`src/config/mod.rs` lists every config loader once:

```rust
nakara::core::configs![
    app::app,
    database::database,
    server::server,
    // nakara:configs:end
];
```

Each entry is `module::loader`. The macro expands to `pub mod app;` and the other modules, and to a `register` function that `src/lib.rs` calls:

```rust
let app = config::register(nakara::core::Application::builder())
    .build()
    .await?;
```

`register` calls `ApplicationBuilder::config(loader)` for each entry. Attributes apply to both the module and its registration, so an entry can depend on a Cargo feature of your application:

```rust
nakara::core::configs![
    app::app,
    session::session,
    #[cfg(feature = "dynamodb")]
    dynamodb::dynamodb_session,
    // nakara:configs:end
];
```

`nakara add` writes `src/config/<name>.rs` and inserts its entry above `// nakara:configs:end`. `nakara remove` deletes both. Registering two loaders for the same config type fails when the application is built.

## One file per service

A config file holds one function that returns one struct, written as a struct literal:

```rust
use nakara::core::env::{self, EnvError};
use nakara::http::ServerConfig;

pub fn server() -> Result<ServerConfig, EnvError> {
    Ok(ServerConfig {
        host: env::string("HTTP_HOST").into(),
        port: env::parse("HTTP_PORT").into(),
        events: env::parse("HTTP_EVENTS").into(),
    })
}
```

Configs that contain named entries, such as database connections, cache stores, or session drivers, hold them in a map built from an array of `(name, value)` pairs:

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
        ]
        .into(),
        events: env::parse("DB_EVENTS").into(),
    })
}
```

`..Default::default()` leaves the remaining fields unset, so the framework default applies to them. `nakara new` and `nakara add` write only the entries for the drivers you chose. Add more entries by hand, for example a second database connection. Each entry reads whatever variables you give it.

## Reading environment variables

The readers live in `nakara::core::env`. They read and parse a variable. They never validate the meaning of a value; the config type does that.

| Reader | Returns |
| --- | --- |
| `env::string("NAME")` | a `StringVar` |
| `env::parse::<T>("NAME")` | a `Var<T>`, parsed with `FromStr` |
| `env::required("NAME")` | `Result<String, EnvError>`, an error when unset |
| `env::optional("NAME")` | `Result<Option<String>, EnvError>` |

Finish a `StringVar` or `Var<T>` with one of:

- `.required()`: the value, or an error when the variable is not set.
- `.optional()`: `Some(value)`, or `None` when the variable is not set.
- `.default(value)`: the value, or `value` when the variable is not set. An invalid value is still an error.

`bool` accepts only `true` and `false`. A value that is not valid UTF-8 is an error.

```rust
use nakara::core::env;

let secret = env::required("BILLING_API_KEY")?;
let currency = env::string("BILLING_CURRENCY").default("USD")?;
let retries: u32 = env::parse("BILLING_RETRIES").default(3)?;
let port: Option<u16> = env::parse("BILLING_PORT").optional()?;
```

## Settings and `.into()`

Most fields of framework config structs have the type `Setting<T>` (`nakara::core::Setting`). A setting is one of three states:

- `Setting::Unset`: the framework default applies.
- `Setting::Value(value)`: the value you gave.
- `Setting::Invalid(error)`: an environment variable that failed to parse, kept until the config is validated.

`.into()` converts a reader or a plain value into a setting:

| Expression | Setting |
| --- | --- |
| `env::string("HTTP_HOST").into()` | `Unset` when not set, `Value` when set |
| `env::parse("HTTP_PORT").into()` | `Unset`, `Value`, or `Invalid` when it does not parse |
| `env::string("DB_CONNECTION").default("sqlite").into()` | always `Value` (or `Invalid`) |
| `"array".into()` | `Value("array")` |
| `Some(8080).into()` / `None.into()` | `Value(8080)` / `Unset` |

Because an invalid value becomes `Setting::Invalid` instead of an early `?` return, the loader does not stop at the first bad variable, and the error is reported when the config is validated.

`Setting::map` converts the value while keeping the state, for example seconds into a `Duration`:

```rust
job_timeout: Setting::from(env::parse::<u64>("QUEUE_JOB_TIMEOUT")).map(Duration::from_secs),
```

Some fields are plain types instead of settings. The logging config is an example; its loader finishes each reader with `.default(..)?`:

```rust
use nakara::core::env::{self, EnvError};
use nakara::logging::{LogColor, LogFormat, LoggingConfig};

pub fn logging() -> Result<LoggingConfig, EnvError> {
    Ok(LoggingConfig {
        filter: env::string("LOG_LEVEL").default("info")?,
        format: env::parse("LOG_FORMAT").default(LogFormat::Compact)?,
        color: env::parse("LOG_COLOR").default(LogColor::Auto)?,
    })
}
```

## Defaults

Defaults belong to the framework, not to your config files. A config file sets only what you want to control, and every unset field uses the framework default. For example, `ServerConfig` falls back to `127.0.0.1` and port `3000`, and `ApplicationConfig` falls back to the `UTC` timezone.

A few configs have a complete fallback, used when the application registers no loader at all: `ApplicationConfig` (no key, `UTC`), `ServerConfig`, `DatabaseConfig`, `HashConfig`, `ScheduleConfig`, `LoggingConfig`, and `RedisConfig` (one connection, `default`, at `127.0.0.1:6379`, database 0). A registered loader always replaces the fallback. Configs whose content is a list that only the application can know, such as `AuthConfig`, have no fallback. Asking for one that is not registered fails with:

```text
configuration error: config `nakara_authentication::AuthConfig` is not registered; add `.config(..)` for it in the application
```

## Loading and validation

Config loaders run lazily:

1. A service asks for its config, for example `ctx.config::<DatabaseConfig>()` in a provider.
2. The framework runs the loader the first time, then calls `Configuration::validate` on the result.
3. A valid value is stored and returned to every later caller. A failed load is not stored, so the next caller runs the loader again.

A process therefore reads only the settings it uses. `migrate` loads the database config but not the session or auth config, and a queue worker does not read the HTTP server's variables. The consequence is that an invalid value in a config the process does not use is not reported by that process.

Logging is the exception: when the `logging` feature is enabled, `Application::builder().build()` validates the logging config immediately, because logging starts before any command runs.

## Errors name the variable, never the value

Errors from the readers and from validation contain the variable name and the reason. They never contain the value, so secrets cannot reach a log or a terminal through a config error:

```text
HTTP_PORT is invalid: invalid digit found in string
BILLING_API_KEY is required
```

The framework adds the config type in front, for example `configuration error: nakara_http::kernel::ServerConfig: HTTP_PORT is invalid: invalid digit found in string`. When you write your own `FromStr` type for `env::parse`, keep the input out of its error message for the same reason.

## The `.env` file

`Application::builder().build()` loads `.env` with [dotenvy](https://crates.io/crates/dotenvy), from the current directory or the nearest parent directory that has one. The rules:

- A missing `.env` is normal and not an error. Any error while reading it, including a syntax error, is ignored.
- Variables already set in the process environment win over `.env`. Deployment settings always override the local file.
- `.env` is for local development. The generated `.gitignore` excludes it. `.env.example` is the committed template, and the CLI keeps it in step with the enabled features.

Run commands from the application root so the right `.env` is found:

```bash
cp .env.example .env
HTTP_PORT=8080 cargo run    # the OS value overrides .env
```

## Application settings

`src/config/app.rs` loads `ApplicationConfig`, the settings of the application as a whole. Every profile reads it:

```rust
use nakara::core::{ApplicationConfig, ApplicationKey, env};

pub fn app() -> Result<ApplicationConfig, env::EnvError> {
    Ok(ApplicationConfig {
        key: ApplicationKey::new(env::string("APP_KEY")),
        timezone: env::string("APP_TIMEZONE").into(),
    })
}
```

- `APP_KEY` is the secret for reversible encryption and encrypted cookie sessions. It must be at least 32 bytes. It is not required to load the config; only a service that needs the key fails without it. Its `Debug` output is `[REDACTED]`.
- `APP_TIMEZONE` is an IANA name such as `Asia/Jakarta`, and defaults to `UTC`. Services that work in local time, such as the scheduler and log timestamps, use it. Stored timestamps stay in UTC.

## Your own config

An application config is any type that implements `nakara::core::Configuration`. Implement `validate` to check the values; the default implementation accepts everything.

```rust
// src/config/billing.rs
use nakara::core::Configuration;
use nakara::core::env::{self, EnvError};

pub struct BillingConfig {
    pub api_key: String,
    pub currency: String,
    pub retries: u32,
}

impl Configuration for BillingConfig {
    fn validate(&self) -> Result<(), String> {
        if self.retries == 0 {
            return Err("BILLING_RETRIES must be greater than 0".into());
        }
        Ok(())
    }
}

pub fn billing() -> Result<BillingConfig, EnvError> {
    Ok(BillingConfig {
        api_key: env::required("BILLING_API_KEY")?,
        currency: env::string("BILLING_CURRENCY").default("USD")?,
        retries: env::parse("BILLING_RETRIES").default(3)?,
    })
}
```

Register it in `src/config/mod.rs`:

```rust
nakara::core::configs![
    app::app,
    billing::billing,
    // nakara:configs:end
];
```

Read it wherever the framework gives you a context. The value is shared as an `Arc<BillingConfig>`:

```rust
// In a provider's register or boot phase
let billing = ctx.config::<BillingConfig>()?;

// From the application, for example in a command
let billing = ctx.app().config::<BillingConfig>()?;
```

Custom drivers receive the same values through `app_config::<T>()` on the context their factory gets: `DriverContext` (session), `StoreContext` (cache), `ConnectionContext` (queue), `DiskContext` (storage), `MailerContext` (mail), and `ScheduleStoreContext` (schedule). A driver never needs to read environment variables itself.

Keep secrets out of `Debug` and out of error messages. If the type derives `Debug`, write the impl by hand for fields such as `api_key`.

## Variable reference

Each package documents its own variables, and [Environment](/reference/environment/) lists all of them with their defaults.
