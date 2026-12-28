---
title: Authentication
description: Guards, drivers, user providers, tokens, session logins, remember me, and login throttling in nakara-authentication.
---

`nakara-authentication` (feature `authentication`) decides who sent a request. It works with **guards**. A guard has a name, such as `web` or `api`. It uses one **driver**, which defines how the request proves who it is, and one **provider**, which defines where users are loaded from.

The framework ships three drivers:

| Driver | Credential | Issues and revokes | Typical use |
| --- | --- | --- | --- |
| `token` | `Authorization: Bearer <token>` | Yes, stored as a SHA-256 hash | APIs, mobile apps, scripts |
| `session` | The session cookie plus a CSRF token | Yes, through the session | Browsers |
| `basic` | `Authorization: Basic base64(uid:password)` on every request | No | Internal tools over HTTPS |

## Installing

```bash
nakara new blog --profile http --with database --driver authentication=session --driver authentication=token
# or, in an existing project
nakara add --driver authentication=token
```

When no driver is chosen, `token` is installed. The `session` driver also enables the `session` feature (see [Sessions](/security/sessions/)). When `database` and `hash` are installed too, the CLI also enables the `authentication-database` bridge. It provides `DatabaseAuthProvider`, the SQL user provider.

## Configuration

`nakara new` writes `src/config/auth.rs` with one driver entry and one guard entry for each chosen driver. With `session` and `token` both chosen, the generated file is:

```rust
use nakara::authentication::AuthConfig;
use nakara::core::env::{self, EnvError};

pub fn auth() -> Result<AuthConfig, EnvError> {
    Ok(AuthConfig {
        guard: env::string("AUTH_GUARD").default("web").into(),
        guards: [
            (
                "web".into(),
                nakara::authentication::GuardConfig {
                    driver: "session".into(),
                    provider: "users".into(),
                },
            ),
            (
                "api".into(),
                nakara::authentication::GuardConfig {
                    driver: "token".into(),
                    provider: "users".into(),
                },
            ),
        ]
        .into(),
        drivers: [
            (
                "session".into(),
                nakara::authentication::DriverConfig::Session(Default::default()),
            ),
            (
                "token".into(),
                nakara::authentication::DriverConfig::Token(
                    nakara::authentication::TokenDriverConfig {
                        prefix: env::string("AUTH_TOKEN_PREFIX").into(),
                        expiry: env::parse("AUTH_TOKEN_EXPIRY").into(),
                        ..Default::default()
                    },
                ),
            ),
        ]
        .into(),
        events: env::parse("AUTH_EVENTS").into(),
        ..Default::default()
    })
}
```

`AuthConfig` has five fields:

- `guard`: the default guard, a key of `guards`. `CurrentUser` uses it.
- `guards`: guard name to `GuardConfig { driver, provider }`.
- `drivers`: driver name to `DriverConfig::Token`, `Session`, `Basic`, or `Custom(kind)`.
- `providers`: provider name to `ProviderConfig::Database(..)` or `ProviderConfig::Custom`.
- `throttle`: limits on failed logins (see [Login throttling](#login-throttling)).

The guards are `web` for `session`, `api` for `token`, and `basic` for `basic`. When several drivers are chosen, the default guard is `web` if `session` was chosen, else `api`, else `basic`. `AUTH_GUARD` overrides it at run time.

Guard and driver names are 1 to 16 characters of `a-z`, `0-9`, or `_`. Two guards may use the same driver. To give a second token guard a different lifetime, add another driver entry under a new name. Tokens are stored with their guard name, so a token issued by `api` is rejected by any other guard.

The config is validated when it loads. The default guard must exist in `guards`, every guard's driver must exist in `drivers`, and every guard's provider must exist in `providers`.

### Declaring the user provider

Each generated guard names the provider `users`. Add that provider to the literal, because validation fails while `providers` is empty:

```rust
use nakara::authentication::{DatabaseProviderConfig, ProviderConfig};

// inside AuthConfig { .. }
providers: [(
    "users".into(),
    ProviderConfig::Database(DatabaseProviderConfig {
        remember_column: Some("remember_token".into()),
        ..Default::default()
    }),
)]
.into(),
```

`DatabaseProviderConfig` maps the users table:

| Field | Default | Meaning |
| --- | --- | --- |
| `table` | `users` | Must equal the `Model` table of the user type |
| `id_column` | `id` | Primary key |
| `uid_column` | `email` | Login identifier passed to `attempt` |
| `password_column` | `password` | Password hash, a text column |
| `remember_column` | `None` | Nullable `VARCHAR(64)` or longer for the remember-me hash. `None` turns remember me off |

### Environment variables

| Variable | Read by | Default |
| --- | --- | --- |
| `AUTH_GUARD` | `guard` | The guard chosen at install time |
| `AUTH_TOKEN_PREFIX` | `TokenDriverConfig::prefix` | None. Set it, for example `nkt_`, to prefix every token |
| `AUTH_TOKEN_EXPIRY` | `TokenDriverConfig::expiry` | `never`. Set a number of seconds to make new tokens expire |

The CLI does not add these variables to `.env.example`. Add them yourself when you want to change the defaults.

## The user model

Derive `Authenticatable` on the user model. The identifier is the field marked `#[auth(id)]`, else the `Model` primary key, else the field named `id`.

```rust
use nakara::authentication::Authenticatable;
use nakara::database::Model;

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "users")]
pub struct User {
    pub id: i64,
    pub email: String,
    pub password: String,
}
```

### UUID or ULID user keys

The user key can be a UUID or a ULID. Mark the model with `primary_key_type` and use the same type in the migration and the model:

```rust
#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "users", primary_key_type = "uuid")]   // or "ulid"
pub struct User {
    pub id: uuid::Uuid,                                // or ulid::Ulid
    pub email: String,
    #[column(hashed)]
    pub password: String,
}
```

```rust
table.uuid("id").primary_key();                        // or table.ulid("id").primary_key()
```

`make:access-token-table` writes `user_id` as a `BIGINT` that matches `table.id()`. For a UUID or ULID user key, edit the generated migration and change that line to `table.uuid("user_id")` or `table.ulid("user_id")`. `DatabaseAuthProvider::<User>::new()` works with every key type.

To end every session of a user, for example after a password reset, implement `Authenticatable` by hand. Return a value from `session_version` that changes, such as a digest of the password hash. A session or remember-me cookie that stored a different value counts as a guest.

### Token ids

The `id` of a token is a `String` in the API (`IssuedToken::id`, `AccessToken::id`, `AccessTokens::revoke`). `SqlCredentialStore` uses the auto-increment `id` column by default and returns the number as text. For ids that do not reveal how many tokens exist, edit the generated migration so `id` is `table.uuid("id").primary_key()` or `table.ulid("id").primary_key()`, and tell the store:

```rust
use nakara::database::{SqlCredentialStore, TokenId};

let store = SqlCredentialStore::new().token_id(TokenId::Uuid); // or TokenId::Ulid
let provider = DatabaseAuthProvider::<User>::with_credentials(store);
```

The store makes the id on insert (UUID v7 or ULID). The token id type is independent of the user key type.

## Registering the provider

The CLI does not register a user provider. Add `DatabaseAuthProvider` to `src/providers/mod.rs` after the database and session providers:

```rust
use nakara::database::DatabaseAuthProvider;

// inside vec![ .. ]
Box::new(DatabaseAuthProvider::<crate::models::user::User>::new()),
```

`DatabaseAuthProvider` runs in HTTP mode. It builds `AuthManager<User>` from `AuthConfig`, finds users through the only `ProviderConfig::Database` entry, and binds `Hash` from your [hash config](/security/hashing/). It stores tokens in the `auth_access_tokens` table through `SqlCredentialStore`. Create that table with:

```bash
cargo run -- make:access-token-table   # or make:access-token-table <table>
cargo run -- migrate
```

When the config declares more than one database provider, choose one with `.user_provider("users")`. To use another table or your own store, use `DatabaseAuthProvider::<User>::with_credentials(store)`.

### Two user types

An application can keep users in two tables, for example `users` and `admins`, each with its own model. Declare one database provider per table, and guards on each:

```rust
// inside AuthConfig { .. }
providers: [
    ("users".into(), ProviderConfig::Database(DatabaseProviderConfig::new().table("users"))),
    ("admins".into(), ProviderConfig::Database(DatabaseProviderConfig::new().table("admins"))),
]
.into(),
guards: [
    ("web".into(), GuardConfig { driver: "session".into(), provider: "users".into() }),
    ("api".into(), GuardConfig { driver: "token".into(), provider: "users".into() }),
    ("admin".into(), GuardConfig { driver: "session".into(), provider: "admins".into() }),
]
.into(),
```

Register one `DatabaseAuthProvider` per type, each with `for_provider` and the name of its provider in `AuthConfig`:

```rust
Box::new(DatabaseAuthProvider::<User>::for_provider("users")),
Box::new(DatabaseAuthProvider::<Admin>::for_provider("admins")),
```

With one user type, `DatabaseAuthProvider::<User>::new()` is enough.

Each type gets its own `AuthManager`, so a controller asks for `Auth<User>` or `Auth<Admin>`, and `auth::<Admin>(["admin"])` guards the admin routes. A manager builds only the guards of its provider. Its default guard is `AuthConfig::guard` when that guard belongs to it. Otherwise it is the only guard of the provider. When the provider has several guards and none is the default, startup fails and asks for `.default_guard("admin")`.

`for_provider` and `user_provider` limit the manager with `AuthManagerBuilder::only_provider(name)`. A manager you build yourself uses the same two calls:

```rust
let admins = AuthManager::<Admin>::builder(config)
    .provider("admins", provider)
    .only_provider("admins")
    .default_guard("admin")
    .build()?;
```

Without `only_provider`, a manager builds every guard of the config and needs every provider registered. `only_provider` fails when the name is not in `AuthConfig::providers` or no guard uses it.

- **Provider names:** `for_provider("admins")` is named `auth:admins`, and `new()` is named `auth`. Two providers with the same name are refused at startup.
- **Tokens:** every type shares the `auth_access_tokens` table by default, and a token is tied to its guard name. Keep the id types of the two models the same. `with_credentials` gives a type its own store.
- **Pruning:** each provider registers its own command, `auth:prune-tokens:users` and `auth:prune-tokens:admins`. With the shared table either one removes the expired tokens of both types. `new()` keeps the name `auth:prune-tokens`.
- **Session:** each guard keeps its own login (`login_web`, `login_admin`), so one browser can be signed in as a user and as an admin.

When the user does not exist, `DatabaseUserProvider` still checks the password against a dummy hash. Both outcomes take about the same time, so response time does not reveal which emails are registered.

## The current user in a controller

| Extractor | Result |
| --- | --- |
| `CurrentUser<User>` | The user of the default guard, or 401 |
| `GuardUser<G, User>` | The user of guard `G::NAME`, or 401 |
| `Auth<User>` | The per-request API: `user`, `check`, `guest`, `id`, `attempt`, `login`, `logout`, `use_guard`, `tokens`, `can` |
| `Extension<User>` | The user stored by the `auth` middleware |

```rust
use nakara::authentication::{CurrentUser, GuardName, GuardUser};
use nakara::http::Json;

struct Web;
impl GuardName for Web {
    const NAME: &'static str = "web";
}

#[controller("/account")]
impl AccountController {
    #[get("/me")]
    async fn me(CurrentUser(user): CurrentUser<User>) -> Json<String> {
        Json(user.email)
    }

    #[get("/dashboard")]
    async fn dashboard(GuardUser { user, .. }: GuardUser<Web, User>) -> Json<String> {
        Json(user.email)
    }
}
```

`Auth<User>` starts on the default guard. `auth.use_guard("api")?` switches it. The user is looked up once per guard and request, then cached.

### Redirecting a guest

`CurrentUser` answers a guest with 401, which suits an API. A page should send the guest to the login form instead. `user!` returns the user, or returns early from the handler with a `303` redirect to the second argument:

```rust
use nakara::http::{HttpResult, Response};

#[get("/profile")]
async fn show(auth: Auth<User>, views: Views) -> HttpResult<Response> {
    let me = nakara::authentication::user!(auth, "/login");
    views.response("profile", nakara::core::json::json!({ "name": me.name }))
}
```

The handler must return `HttpResult<Response>`, because the macro does `return Ok(response)`. When the check itself fails, for example the store is down, the macro returns the error response and not a redirect. Without the macro, call `auth.user_or_redirect("/login").await`, which gives `Result<User, Box<Response>>`.

## Middleware

| Middleware | Name | Behavior |
| --- | --- | --- |
| `auth::<User>(["web", "api"])` | `auth` | The first listed guard that authenticates the request wins. Stores the guard name (`AuthenticatedGuard`) and the user in the request extensions. Otherwise it answers with the 401 of the last guard |
| `guest::<User>(["web"])` | `guest` | 403 when any listed guard already authenticates the request. Use it on login and registration routes |

```rust
use nakara::authentication::{auth, guest};

#[controller("/api")]
#[middleware(auth::<User>(["api"]))]
impl OrdersController {
    #[get("/orders")]
    async fn index(Extension(user): Extension<User>) -> Json<Vec<Order>> { /* ... */ }

    #[post("/login")]
    #[skip_middleware("auth")]
    #[middleware(guest::<User>(["api"]))]
    async fn login(/* ... */) -> Response { /* ... */ }
}
```

The middleware can also join a group in `src/kernel.rs`, for example `.append_to_group("api", auth::<User>(["api"]))`. See [Middleware](/basics/middleware/) for groups and `#[skip_middleware]`. The `abilities` and `ability` middleware are part of [Authorization](/security/authorization/).

## Token guards

A token has the form `<prefix><64 hex characters><8 hex CRC-32 checksum>`. The prefix is empty unless you set `AUTH_TOKEN_PREFIX`, and a prefix such as `nkt_` lets secret scanners recognise a leaked token. Tokens live until they are revoked unless you set `AUTH_TOKEN_EXPIRY`. A value with the wrong prefix, length, characters, or checksum is rejected without a store query. Only the SHA-256 hash is stored. Changing `AUTH_TOKEN_PREFIX` invalidates every token issued before.

### Logging in

`attempt` checks the credentials and, on success, issues a token named `login` with every ability (`*`). `TokenResponse` is the RFC 6749 body and sends `Cache-Control: no-store` and `Pragma: no-cache`.

```rust
use nakara::authentication::Auth;
use nakara::http::{IntoResponse, Json, Response, StatusCode};

#[derive(serde::Deserialize)]
struct Credentials {
    email: String,
    password: String,
}

#[post("/login")]
async fn login(auth: Auth<User>, Json(input): Json<Credentials>) -> Response {
    let api = match auth.use_guard("api") {
        Ok(api) => api,
        Err(error) => return error.into_response(),
    };
    match api.attempt(&input.email, &input.password, false).await {
        Ok((_, ticket)) => match ticket.token_response() {
            Some(body) => body.into_response(),
            None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        },
        Err(error) => error.into_response(),
    }
}
```

Returning an `AuthError` with `?` from a handler that returns `HttpResult<T>`, or converting it with `error.into_response()`, keeps the `WWW-Authenticate` and `Retry-After` headers.

```bash
curl -s -X POST http://127.0.0.1:3000/api/login \
  -H 'Content-Type: application/json' \
  -d '{"email":"user@example.com","password":"password123"}'
# {"access_token":"...","token_type":"Bearer"}

curl -s http://127.0.0.1:3000/api/orders -H 'Authorization: Bearer ...'
```

### Issuing and revoking tokens

`auth.tokens()` returns the `AccessTokens` of a token guard (`None` for other drivers):

```rust
use nakara::authentication::Expires;

let tokens = auth.tokens().ok_or("not a token guard")?;
let issued = tokens.issue(user.id, "deploy-script", &["orders:read"], Expires::Default).await?;
// issued.token is the only time the plain value exists

let mine = tokens.list(user.id).await?;          // live tokens, newest first
tokens.revoke(user.id, &issued.id).await?;       // one token
let current = auth.token().await?;               // the token this request presents
tokens.revoke_all(user.id, current.as_ref().map(|t| t.id.as_str())).await?; // after a password change
```

`Expires` is `Default` (the driver's `expiry`), `At(unix_seconds)`, or `Never`. `auth.logout()` revokes the token of the current request.

### Extra token columns

The token table may have more columns than the generated migration. `SqlCredentialStore` reads and writes only `id`, `hash`, `user_id`, `guard`, `name`, `abilities`, `last_used_at`, and `expires_at`. It ignores any other column, and you cannot rename or drop those.

Add the column in the generated migration. It must be nullable or have a default, because the store's `INSERT` does not set it:

```rust
table.string("device", 255).null();
```

`NewAccessToken` and `AccessToken` carry no extra data, so `issue` cannot set the column. Update the row after `issue`, with the id it returned:

```rust
use nakara::database::{Conditions, Db};

let issued = tokens.issue(user.id, "mobile", &["*"], Expires::Default).await?;

Db::update("auth_access_tokens")?
    .set("device", "iPhone 15")?
    .where_eq("id", issued.id.parse::<i64>()?)? // UUID or ULID ids: pass `issued.id.as_str()`
    .execute()
    .await?;
```

`issue` and the update are two statements. If the update fails, the token exists without its data. `SqlCredentialStore` writes on the default connection and takes no transaction, so you cannot make them atomic. A separate table keyed by the token id (for example `token_devices`) avoids changing the token table.

To read the column, query the table directly with `Db::table("auth_access_tokens")` and the token id. `AccessToken` does not carry it.

Expired tokens stay in the table until you prune them. Run this from cron or the [scheduler](/digging-deeper/scheduling/). Tokens that never expire are kept.

```bash
cargo run -- auth:prune-tokens
```

### Challenges

| Situation | Status | Header |
| --- | --- | --- |
| No token | 401 | `WWW-Authenticate: Bearer realm="app"` |
| Unknown, expired, revoked, or malformed token | 401 | `WWW-Authenticate: Bearer realm="app", error="invalid_token"` |
| Token lacks an ability | 403 | `WWW-Authenticate: Bearer realm="app", error="insufficient_scope", scope="a b"` |

Set `realm` in `TokenDriverConfig` to change `app`.

## Session guards

A session guard keeps the user id in the request's session under `login_<guard>`, so a browser can be logged in on `web` and `admin` at the same time. It needs the session middleware in the `web` group (see [Sessions](/security/sessions/)).

Every request with an unsafe method (anything but GET, HEAD, and OPTIONS) must carry the session's CSRF token in `X-CSRF-Token` or the `_token` form field. That includes the first login, so the browser fetches a guest token first. `login` and `logout` regenerate the session id and the CSRF token.

```rust
use nakara::authentication::Auth;
use nakara::http::{Form, IntoResponse, Json, Response};
use nakara::session::CsrfToken;

#[derive(serde::Deserialize)]
struct WebLogin {
    email: String,
    password: String,
    remember: Option<String>,
}

#[controller]
#[middleware_group("web")]
impl WebAuthController {
    #[get("/csrf")]
    async fn csrf(CsrfToken(token): CsrfToken) -> Json<String> {
        Json(token)
    }

    #[post("/login")]
    async fn login(auth: Auth<User>, Form(input): Form<WebLogin>) -> Response {
        let web = match auth.use_guard("web") {
            Ok(web) => web,
            Err(error) => return error.into_response(),
        };
        let remember = input.remember.is_some();
        match web.attempt(&input.email, &input.password, remember).await {
            Ok((_, ticket)) => {
                let mut response = Json(ticket.csrf.clone()).into_response();
                ticket.apply_cookies(&mut response); // the remember-me cookie
                response
            }
            Err(error) => error.into_response(),
        }
    }

    #[post("/logout")]
    async fn logout(auth: Auth<User>) -> Response {
        match auth.use_guard("web") {
            Ok(web) => match web.logout().await {
                Ok(ticket) => {
                    let mut response = Json("logged out").into_response();
                    ticket.apply_cookies(&mut response); // clears remember_web
                    response
                }
                Err(error) => error.into_response(),
            },
            Err(error) => error.into_response(),
        }
    }
}
```

With `SESSION_SECURE=false`, as in the generated `.env.example`, the cookie is `nakara_session`. In production, with `secure` on, it is `__Host-nakara_session`.

```bash
# 1. Get a guest session cookie and its CSRF token.
curl -i http://127.0.0.1:3000/csrf

# 2. Log in. The first login also needs the guest cookie and token.
#    remember=on also sets the remember_web cookie.
curl -i -X POST http://127.0.0.1:3000/login \
  -H 'Cookie: nakara_session=<guest-cookie>' \
  --data-urlencode '_token=<guest-csrf>' \
  --data-urlencode 'email=user@example.com' \
  --data-urlencode 'password=password123' \
  --data-urlencode 'remember=on'

# 3. Login rotates the session id and the token. Use the new ones.
curl -i -X POST http://127.0.0.1:3000/logout \
  -H 'Cookie: nakara_session=<login-cookie>' \
  -H 'X-CSRF-Token: <login-csrf>'
```

A request with `Authorization: Bearer …` follows the token flow and needs no CSRF token, even when the browser also sends a session cookie. Never store a bearer token in a cookie.

### Remember me

`attempt(.., true)` or `login(.., true)` sets the cookie `remember_<guard>`. The cookie lives for `remember_seconds`, which defaults to 30 days, and uses the attributes of the session cookie. The provider stores only a SHA-256 hash of the token, bound to the user's `session_version`.

- A user has one remembered browser at a time. A new remembered login replaces the old one.
- Logout deletes the token and clears the cookie, so remembered logins end on every browser.
- The cookie restores a login only on a request that passes the CSRF check.
- Without `remember_column`, `login(.., true)` fails with `AuthError::Unsupported`.

```rust
nakara::authentication::DriverConfig::Session(nakara::authentication::SessionDriverConfig {
    remember_seconds: (14 * 24 * 3600).into(),
}),
```

## Basic guards

The `basic` driver checks `Authorization: Basic` with the provider on every request. It cannot log in or out (`logout` answers 400). A 401 carries `WWW-Authenticate: Basic realm="app", charset="UTF-8"`. Each request runs the password hash, and the credentials are only base64, so use it over HTTPS only.

`BasicDriverConfig::token_guard` names a token guard. A password that has that guard's token format is then checked as a token, and the user name is ignored. This allows `curl -u x:<token>`. A token-shaped value that fails is never checked as a password.

```rust
nakara::authentication::DriverConfig::Basic(nakara::authentication::BasicDriverConfig {
    token_guard: "api".into(),
    ..Default::default()
}),
```

## Login throttling

Failed `attempt` and `validate` calls and failed basic checks are counted with two limits:

| Counter | Field | Default |
| --- | --- | --- |
| Per guard, user, and client address | `max_attempts` in `decay_seconds` | 5 in 60 seconds |
| Per guard and user | `account_max_attempts` in `account_decay_seconds` | 100 in 3600 seconds |

A successful login clears only the first counter. Over a limit, even the right password gets `AuthError::TooManyAttempts`: a 429 with `Retry-After`. The client address comes from `ClientAddress`, which the server adapter sets from the socket. Without an address, only the per-account limit applies.

```rust
use nakara::authentication::ThrottleConfig;

// inside AuthConfig { .. }
throttle: ThrottleConfig {
    max_attempts: 10.into(),
    decay_seconds: 120.into(),
    ..Default::default()
},
// or: throttle: ThrottleConfig::disabled(),
```

Counters live in `MemoryThrottleStore`, which is per process. With several servers, implement `ThrottleStore` on a shared backend and pass it to `AuthManagerBuilder::throttle_store`.

## Errors

| `AuthError` | Status | Code |
| --- | --- | --- |
| `Unauthorized` | 401 | `E_UNAUTHORIZED_ACCESS` |
| `InvalidCredentials` | 401 | `E_INVALID_CREDENTIALS` |
| `CsrfMismatch` | 403 | `E_CSRF_TOKEN_MISMATCH` |
| `InsufficientScope` | 403 | `E_INSUFFICIENT_SCOPE` |
| `TooManyAttempts` | 429 | `E_TOO_MANY_ATTEMPTS` |
| `UnknownGuard` | 400 | `E_UNKNOWN_GUARD` |
| `Unsupported` | 400 | `E_UNSUPPORTED_ACTION` |
| `Internal` | 500 | `E_AUTH_INTERNAL` |

The message of an `Internal` error is logged, not sent.

## Custom drivers and stores

- **Driver:** implement `Guard<U>`, register it with `AuthManagerBuilder::extend("ldap", |ctx| Ok(LdapGuard::new(ctx.name())))`, and configure it as `DriverConfig::Custom("ldap".into())`. The factory receives a `GuardContext` with the guard name, its config, the provider, the credential store, the throttler, and the session manager.
- **Token storage:** implement `CredentialStore<Id>`. `create`, `find`, and `revoke` are enough for login and logout. Named tokens, abilities, listing, `revoke_all`, and `prune` need the other methods. `SqlCredentialStore` implements all of them.
- **Users:** implement `UserProvider<U>` (`find_by_id`, `verify_credentials`, and the remember-token methods) and bind it with `AuthManagerBuilder::provider(name, Arc::new(provider))`. Declare it as `ProviderConfig::Custom`.

For tests, `auth.authenticate_as_client(&user).await?` returns request headers that authenticate as `user` on the current guard. See [Testing](/reference/testing/).
