---
title: Authorization
description: Roles, permissions, and token abilities with nakara-authorization.
---

[Authentication](/security/authentication/) decides who sent a request. Authorization decides what that user, or the credential they used, may do. `nakara-authorization` (feature `authorization`) provides two independent checks:

- **Roles and permissions:** what the *user* may do, checked in code.
- **Abilities:** what the *access token* may do, checked by route middleware. This part needs the `authorization-authentication` bridge, which the CLI enables when `authorization` and `authentication` are both installed.

```bash
nakara add authorization
```

The package has no config file and no provider.

## Roles and permissions

| Item | Purpose |
| --- | --- |
| `Role(String)` | A role name, such as `admin` or `user` |
| `Permission(String)` | A permission name, such as `todos:create` |
| `trait Authorize` | `has_permission(&self, &Permission) -> bool` |
| `Principal<I = i64>` | A user id and a role, with a built-in `Authorize` implementation |
| `require(&principal, "perm")` | Shorthand for `has_permission` with a string |
| `owns(&principal, owner_id)` | `true` for `admin`, or when `user_id == owner_id` |

The built-in `Principal` rules are fixed:

- `admin` holds every permission.
- `user` holds `todos:create`, `todos:read`, `todos:update-own`, `todos:delete-own`, `orders:read`, `orders:create`, and `orders:pay`.
- Any other role holds none.

```rust
use nakara::authorization::{Principal, Role, owns, require};
use nakara::http::{HttpError, HttpResult};

fn principal(user: &User) -> Principal {
    Principal {
        user_id: user.id,
        role: Role(user.role.clone()),
    }
}

async fn update(user: &User, todo: &Todo) -> HttpResult<()> {
    let principal = principal(user);
    if !require(&principal, "todos:update-own") || !owns(&principal, todo.user_id) {
        return Err(HttpError::Forbidden("not allowed".into()));
    }
    // ...
    Ok(())
}
```

### Your own rules

To use other rules, implement `Authorize` on your own type, for example the user model or a struct loaded from a permissions table. `require` accepts any `Authorize`.

```rust
use nakara::authorization::{Authorize, Permission, require};

impl Authorize for User {
    fn has_permission(&self, permission: &Permission) -> bool {
        self.permissions.iter().any(|name| *name == permission.0)
    }
}

if !require(&user, "reports:export") {
    return Err(HttpError::Forbidden("not allowed".into()));
}
```

The user provider loads the user from the store on every authenticated request, so role and permission fields are always current.

## Token abilities

A token is issued with a list of abilities. `*` grants all of them:

```rust
use nakara::authentication::Expires;

let tokens = auth.tokens().ok_or("not a token guard")?;
tokens.issue(user.id, "reporting", &["orders:read", "reports:export"], Expires::Default).await?;
```

The token issued by `attempt` and `login` is named `login` and carries `*`. Session logins and basic password logins are first-party and hold every ability. Abilities limit a token, but they never grant more than the user may do. Combine them with the role and permission checks above when both matter.

### Middleware

| Middleware | Name | Passes when |
| --- | --- | --- |
| `abilities::<User>(["a", "b"])` | `abilities` | The credential holds every listed ability |
| `ability::<User>(["a", "b"])` | `ability` | The credential holds at least one listed ability |

Both run after `auth`, which records the guard that accepted the request. Without `auth`, they answer 401. A missing ability is a 403. On a token guard, that 403 carries `WWW-Authenticate: Bearer realm="app", error="insufficient_scope", scope="a b"`.

```rust
use nakara::authentication::auth;
use nakara::authorization::{abilities, ability};

#[controller("/api/orders")]
#[middleware(auth::<User>(["api"]))]
impl OrdersController {
    #[get("/")]
    #[middleware(abilities::<User>(["orders:read"]))]
    async fn index(/* ... */) -> HttpResult<Json<Vec<Order>>> { /* ... */ }

    #[post("/")]
    #[middleware(ability::<User>(["orders:create", "orders:admin"]))]
    async fn store(/* ... */) -> HttpResult<StatusCode> { /* ... */ }
}
```

They can also join a middleware group in `src/kernel.rs`:

```rust
HttpKernel::new(app)
    .providers(providers::all())
    .routes(modules::routes())
    .append_to_group("api", auth::<User>(["api"]))
    .append_to_group("api", abilities::<User>(["orders:read"]))
```

### Checks in code

`Auth<User>` exposes the same checks for a handler:

```rust
use nakara::authentication::Auth;
use nakara::http::IntoResponse;

#[get("/export")]
async fn export(auth: Auth<User>) -> Response {
    let api = match auth.use_guard("api") {
        Ok(api) => api,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = api.require_abilities(&["reports:export"]).await {
        return error.into_response(); // 401 or 403 with the challenge
    }
    // ...
}
```

| Method | Result |
| --- | --- |
| `auth.can("ability")` | Whether the credential holds the ability. It does not check that the request is authenticated |
| `auth.require_abilities(&[..])` | `Unauthorized` without a user, else `InsufficientScope` unless every ability is held |
| `auth.require_any_ability(&[..])` | Like `require_abilities`, but one ability is enough |
| `auth.token()` | The `AccessToken` of the request, with `name`, `abilities`, and `can("ability")` |

`AccessToken::can` returns `true` for the exact ability or for `*`. The abilities middleware reads the token from the store once more, which adds one indexed query to routes that check abilities.
