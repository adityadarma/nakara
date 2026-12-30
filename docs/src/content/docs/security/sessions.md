---
title: Sessions and CSRF
description: Store per-browser state with the database, redis, file, cookie, or array drivers, and protect forms with CSRF tokens.
---

`nakara-session` keeps state for a browser between requests: the logged-in user of a session guard, flash messages, or any value a handler stores. It also provides CSRF protection for those requests.

Sessions only run in HTTP processes. Workers, schedulers, and console commands need no session settings.

## Installing

Choose one or more drivers when you create the project, or add them later:

```bash
nakara new blog --with http,session --driver session=database
# or, in an existing project
nakara add session --driver session=redis
```

The `session` feature is turned on with `authentication` as well. The CLI writes `src/config/session.rs`, registers `SessionProvider` in `src/providers/mod.rs`, and adds two lines to `.env.example`:

```dotenv
SESSION_DRIVER=database
SESSION_SECURE=false
```

The `database` driver needs the `database` feature, and the `redis` driver needs `redis`. The CLI enables them and writes `SessionProvider::new().depends_on(&["database"])` (or `"redis"`) so the connection exists before sessions start.

## Configuration

`nakara new` writes a struct literal with one entry per chosen driver:

```rust
use nakara::core::env::{self, EnvError};
use nakara::session::SessionConfig;

pub fn session() -> Result<SessionConfig, EnvError> {
    Ok(SessionConfig {
        driver: env::string("SESSION_DRIVER").default("database").into(),
        lifetime_seconds: env::parse("SESSION_LIFETIME").into(),
        secure: env::parse("SESSION_SECURE").into(),
        drivers: [
            ("array".into(), nakara::session::SessionDriverConfig::Memory),
            (
                "cookie".into(),
                nakara::session::SessionDriverConfig::Cookie(nakara::session::CookieDriverConfig::default()),
            ),
            (
                "database".into(),
                nakara::session::SessionDriverConfig::Database(nakara::session::DatabaseDriverConfig {
                    table: env::string("SESSION_TABLE").into(),
                    ..Default::default()
                }),
            ),
            (
                "file".into(),
                nakara::session::SessionDriverConfig::File(Default::default()),
            ),
            (
                "redis".into(),
                nakara::session::SessionDriverConfig::Redis(nakara::session::RedisDriverConfig {
                    prefix: env::string("SESSION_PREFIX").into(),
                    ..Default::default()
                }),
            ),
        ]
        .into(),
        ..Default::default()
    })
}
```

`SESSION_DRIVER` must name a key of `drivers`. Each driver's settings are checked when the config loads, but values that only the driver in use needs (such as `APP_KEY` for `cookie`) are only required for that driver. There is no fallback config: an HTTP application with `SessionProvider` must register `src/config/session.rs`.

| Variable | Default | Meaning |
| --- | --- | --- |
| `SESSION_DRIVER` | the driver chosen at install | Key of `drivers` to use |
| `SESSION_LIFETIME` | `7200` (2 hours) | Idle lifetime in seconds. Greater than zero, at most 400 days |
| `SESSION_SECURE` | `true` | `Secure` cookie attribute. Set `false` only for local development over plain HTTP |
| `SESSION_TABLE` | `sessions` | Table of the `database` driver |
| `SESSION_PREFIX` | `nakara_session:` | Key prefix of the `redis` driver |

See [Environment Variables](/reference/environment/) for every variable.

### Cookie and lifetime settings

The other fields of `SessionConfig` are not read from env by the generated config. Set them in `src/config/session.rs` when you need them:

```rust
use nakara::session::{SameSite, SessionConfig};

Ok(SessionConfig {
    driver: env::string("SESSION_DRIVER").default("database").into(),
    lifetime_seconds: env::parse("SESSION_LIFETIME").into(),
    secure: env::parse("SESSION_SECURE").into(),
    absolute_lifetime_seconds: (24 * 3600u64).into(),
    same_site: SameSite::Strict.into(),
    drivers: [/* ... */].into(),
    ..Default::default()
})
```

| Field | Default | Rules |
| --- | --- | --- |
| `lifetime_seconds` | 2 hours | Idle lifetime: the session expires this long after its last write |
| `absolute_lifetime_seconds` | 7 days | Ends the session this long after login (or the first write, for a guest), however active it is. Greater than `lifetime_seconds`, at most 400 days |
| `cookie` | `__Host-nakara_session` or `nakara_session` | Letters, digits, `_`, `-`, or `.` |
| `secure` | `true` | |
| `same_site` | `SameSite::Lax` | `Lax`, `Strict`, or `None`. `None` requires `secure` |
| `path` | `/` | Starts with `/`, no spaces or `;` |
| `domain` | unset | Unset sends the cookie only to the host that set it |

The cookie is always `HttpOnly`. When `cookie` is unset, the name is `__Host-nakara_session` if `secure` is on, `path` is `/`, and no `domain` is set; otherwise it is `nakara_session`. A name you choose that starts with `__Host-` must meet the same three conditions. The `__Host-` prefix stops another host or path from overwriting the cookie.

`SameSite` parses `lax`, `strict`, or `none` in any case, so you can add `same_site: env::parse("SESSION_SAME_SITE").into()` if you want it from the environment.

A session ends at the idle or the absolute limit, whichever comes first. Logging in starts the absolute lifetime over.

## Drivers

| Driver | Storage | Notes |
| --- | --- | --- |
| `database` | One row per session in a table | Needs the `database` feature and the session table migration |
| `redis` | One key per session, `<prefix><hash>`, with a Redis expiry | Needs the `redis` feature. Redis deletes expired sessions itself |
| `file` | One file per session in `storage/sessions` | One server, or several servers sharing the directory |
| `cookie` | The whole session, encrypted into the cookie | Nothing on the server. Needs `APP_KEY` |
| `array` | In-process map | Lost on restart, not shared between processes. For tests and local work |

Stores never see a usable session id: rows, keys, and file names use the SHA-256 hex digest of the id.

### database

The default table is `sessions`. Create its migration with:

```bash
cargo run -- make:session-table          # table `sessions`
cargo run -- make:session-table web_sessions
cargo run -- migrate
```

The table has `id` (`CHAR(64)` primary key, the SHA-256 hex of the session id), `payload` (`TEXT`), and `expires_at` (`BIGINT`, Unix seconds), with an index on `expires_at`. If you pass a different table name, set `SESSION_TABLE` to match.

`DatabaseDriverConfig` has two fields:

| Field | Default | Meaning |
| --- | --- | --- |
| `connection` | the default connection | Name of a database connection |
| `table` | `sessions` | Table name: a plain identifier of `a-z`, `0-9`, and `_` |

`nakara-session` does not depend on the ORM. The `database` driver calls the `SessionDatabase` trait, which it resolves from the container as `SessionDatabaseService`. `DatabaseProvider` binds an SQL implementation when both the `session` and `database` features are on. To add columns such as `user_id`, or to use another database library, bind your own `SessionDatabaseService`.

### redis

`RedisDriverConfig` has `connection` (unset means the `default` Redis connection, see [Redis](/digging-deeper/redis/)) and `prefix` (default `nakara_session:`). Set a prefix when sessions share a Redis database with other data.

### file

`FileDriverConfig` has two fields, which the generated config leaves at their defaults:

| Field | Default | Meaning |
| --- | --- | --- |
| `path` | `storage/sessions` | Directory, relative to the working directory |
| `fsync` | `true` | Flush every write to disk before returning |

With `fsync` on, a session survives a crash or power loss. Turning it off saves a few milliseconds per write on systems where a flush is slow (macOS, network disks), but the newest sessions may be lost or unreadable after a crash. To change either value, write it in `src/config/session.rs`:

```rust
(
    "file".into(),
    nakara::session::SessionDriverConfig::File(nakara::session::FileDriverConfig {
        path: "/var/lib/blog/sessions".to_owned().into(),
        fsync: false.into(),
    }),
),
```

### cookie

The session is encrypted into the cookie with XChaCha20-Poly1305. The key is derived from the application-wide `APP_KEY` (see [Encryption](/security/encryption/)), so the client can neither read nor change the content.

Keep these limits in mind:

- Browsers limit a cookie to about 4 KB, so keep the session small.
- Regenerating or invalidating the session cannot revoke a copied cookie. A copy stays valid until it expires.
- Changing `APP_KEY` ends every cookie session.

`CookieDriverConfig::key` is a legacy per-driver key, kept only to migrate existing cookie ciphertext. It must be at least 32 bytes. Leave it unset to use `APP_KEY`.

### array

`SessionDriverConfig::Memory`, configured under the name `array`. Use it in tests, or when one process is enough and losing sessions on restart is fine.

## Starting sessions

The CLI registers `SessionProvider`, but you add the middleware yourself. Put both in the `web` group of the HTTP kernel in `src/kernel.rs`:

```rust
use nakara::prelude::*;

pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        .middleware_group("web", [
            HttpMiddleware::container(nakara::session::start_http),
            HttpMiddleware::new(nakara::session::verify_csrf_http),
        ])
        .routes(crate::controllers::routes())
        .routes(crate::modules::routes())
}
```

- `start_http` loads the session from the cookie before the handler and saves it afterwards.
- `verify_csrf_http` checks the CSRF token. It must run after `start_http`.

Then join the group from a controller with `#[middleware_group("web")]` (see [Middleware](/basics/middleware/)).

A session with no values sends no cookie and writes nothing. API requests that never touch the session cost no storage.

## Using the session

Take `Session` as an extractor. Values are stored as JSON:

```rust
use nakara::http::StatusCode;
use nakara::prelude::*;
use nakara::session::Session;

pub struct CartController;

#[controller("/cart")]
#[middleware_group("web")]
impl CartController {
    #[get("/")]
    async fn show(session: Session) -> HttpResult<Json<Vec<u64>>> {
        Ok(Json(session.get::<Vec<u64>>("cart").unwrap_or_default()))
    }

    #[post("/{item}")]
    async fn add(session: Session, nakara::http::Path(item): nakara::http::Path<u64>) -> HttpResult<StatusCode> {
        let mut cart: Vec<u64> = session.get("cart").unwrap_or_default();
        cart.push(item);
        session.put("cart", cart).map_err(HttpError::internal)?;
        session.flash("status", "Item added").map_err(HttpError::internal)?;
        Ok(StatusCode::NO_CONTENT)
    }
}
```

| Method | Effect |
| --- | --- |
| `get::<T>(key)` | The value, or `None` when missing or stored with another type |
| `has(key)` | Whether the key exists |
| `all()` | Every value, including `_token` |
| `put(key, value)` | Store a value, replacing any earlier one |
| `forget(key)` | Remove a key and return its JSON value |
| `pull::<T>(key)` | Remove a key and return it as `T` |
| `flash(key, value)` | Store a value for this request and the next one only |
| `flash_redirect(to, key, value)` | `flash`, then a `303 See Other` to `to`. For the answer to a form post |
| `redirect_with_status(to, message)` | Flash `message` as `status` (the success alert of `nakara-view`), then redirect |
| `redirect_with_error(to, message)` | Flash `message` as `error` (the error alert of `nakara-view`), then redirect |
| `reflash()` | Keep the previous request's flashed values one more request |
| `clear()` | Remove every value, including the CSRF token. Keeps the id |
| `regenerate()` | Move the values to a new id and destroy the old one |
| `invalidate()` | `clear()` plus `regenerate()` |
| `restart_lifetime()` | Start the absolute lifetime over |
| `id()`, `is_loaded()` | The current id, and whether the request came with a valid session |

Call `regenerate()` whenever the user's privileges change, so an id planted before login is worthless afterwards. The session guard does this for you at login and logout (see [Authentication](/security/authentication/)). `regenerate()` does not restart the absolute lifetime, so code that renews the id on a timer cannot keep a stolen cookie alive.

Clones of `Session` share one state, so changes made in middleware, guards, and handlers of the same request all reach the response.

## CSRF protection

Each session holds a CSRF token under the key `_token`: 64 hex characters, created on first use.

`verify_csrf_http` checks every request whose method is not GET, HEAD, or OPTIONS. The token is read from the `X-CSRF-Token` header, or else from the `_token` field of an `application/x-www-form-urlencoded` body. The header wins. A request with a valid session and a missing or wrong token gets 403 `CSRF token mismatch`. Tokens are compared by their SHA-256 digests, so timing does not reveal how much matched.

Two kinds of request pass the middleware without a token:

- Requests without a loaded session, such as a guest's first request.
- Requests with an `Authorization: Bearer <token>` header, since they do not rely on the cookie.

### Giving the token to the client

The `CsrfToken` extractor returns the token and creates it when needed. A GET endpoint can return it, and the session middleware then sends the guest cookie:

```rust
use nakara::session::CsrfToken;

#[get("/csrf")]
async fn csrf(CsrfToken(token): CsrfToken) -> Json<String> {
    Json(token)
}
```

In an HTML form, render it as a hidden field:

```html
<form method="post" action="/profile">
  <input type="hidden" name="_token" value="{{ csrf }}">
  ...
</form>
```

A JavaScript client sends it in the `X-CSRF-Token` header instead.

### Requiring CSRF on a guest's first request

Because `verify_csrf_http` lets requests without a session pass, add the `VerifiedCsrf` extractor to unsafe routes that must reject even a first request without a cookie, such as registration:

```rust
use nakara::http::StatusCode;
use nakara::session::VerifiedCsrf;

#[post("/register")]
async fn register(_csrf: VerifiedCsrf, /* ... */) -> HttpResult<StatusCode> {
    Ok(StatusCode::CREATED)
}
```

The session guard checks CSRF before it looks at login credentials, so the first login POST also needs a token from a `CsrfToken` endpoint.

Use `session.regenerate_token()` to replace the token, and `session.verify_token(Some(value))` to check one by hand. `nakara::session::supplied_csrf_token(&headers, Some(&body))` returns the token a request supplies.

## Pruning expired sessions

Expired rows and files are removed when they are read. Sessions that are never read again stay until `session:prune` removes them. Requests never prune. Run the command from cron or the [scheduler](/digging-deeper/scheduling/), for example every hour:

```bash
cargo run -- session:prune
```

| Driver | What `session:prune` does |
| --- | --- |
| `database` | Deletes expired rows in batches of 1,000, re-checking `expires_at` so a session renewed by a concurrent request stays |
| `file` | Removes expired files, unreadable files, and temporary files left for more than 10 minutes. Other files in the directory are left alone |
| `redis` | Nothing to do: every key has an expiry |
| `cookie` | Nothing to do: the session is in the cookie |
| `array` | Removes expired entries of the running process only |

`session:prune` starts only the `session` provider and the providers it names in `depends_on`. If the database or Redis connection is missing, add it with `SessionProvider::new().depends_on(&["database"])` in `src/providers/mod.rs`. Projects from `nakara new` get this list from the enabled features.

## Custom drivers

A backend the framework does not ship, such as DynamoDB, is an integration that lives in your application. Implement `SessionStore`:

```rust
use nakara::session::{SessionFuture, SessionStore, StoredSession};

pub struct DynamoDbSessionStore { /* client, table */ }

impl SessionStore for DynamoDbSessionStore {
    fn read<'a>(&'a self, key: &'a str) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async move { /* return None for an expired session */ todo!() })
    }

    fn write<'a>(&'a self, key: &'a str, payload: &'a str, expires_at: i64) -> SessionFuture<'a, ()> {
        Box::pin(async move { todo!() })
    }

    fn destroy<'a>(&'a self, key: &'a str) -> SessionFuture<'a, ()> {
        Box::pin(async move { todo!() })
    }

    fn prune(&self, _before: i64) -> SessionFuture<'_, u64> {
        // The table's TTL on `expires_at` deletes expired items.
        Box::pin(async { Ok(0) })
    }
}
```

`key` is the SHA-256 hex of the session id, and `expires_at` is in Unix seconds. A store must return `None` from `read` for an expired session. If you do not implement `prune`, `session:prune` fails with an error for which `SessionError::is_unsupported()` is true.

Name the driver in the config with `SessionDriverConfig::Custom`, and register a factory on the provider:

```rust
// src/config/session.rs
("dynamodb".into(), nakara::session::SessionDriverConfig::Custom("dynamodb".into())),

// src/providers/mod.rs
Box::new(SessionProvider::new().extend("dynamodb", |ctx| {
    let config = ctx.app_config::<crate::config::dynamodb::DynamoDbSessionConfig>()?;
    Ok(std::sync::Arc::new(DynamoDbSessionStore::new(&config)))
})),
```

The factory receives a `DriverContext` with `name()`, `config()`, `container()`, and `app_config::<T>()`. Read your driver's settings in your own config loader, register it in `nakara::core::configs![..]`, and fetch it with `app_config`. Factories should not read env themselves. Only the factory of the driver in use runs.
