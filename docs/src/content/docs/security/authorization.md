---
title: Authorization
description: Gates, policies, and token abilities with nakara-authorization.
---

[Authentication](/security/authentication/) decides who sent a request. Authorization decides what that user, or the credential they used, may do. `nakara-authorization` (feature `authorization`) provides two independent checks:

- **Gate and policies:** what the *user* may do, by rules you write.
- **Token abilities:** what the *access token* may do, checked by route middleware. The `Authz` extractor, the `can` middleware, and this part need the `authorization-authentication` bridge, which the CLI enables when `authorization` and `authentication` are both installed.

```bash
nakara add authorization
```

The package has no config file and no provider.

## Gate abilities and token abilities

Both checks use the word "ability", but they are separate and answer different questions.

| | Gate abilities | Token abilities |
| --- | --- | --- |
| Question | What may the *user* do? | What may this *access token* do? |
| Defined | In your code, with `Gate::define` or a `Policy`. Example: `edit-post` | As strings when the token is issued. Example: `orders:read` |
| Stored | Nowhere, they are code | In the token store, with the token |
| Checked by | `can` middleware, `Authz`, `gate.allows_for(..)` | `abilities` and `ability` middleware, `auth.can(..)` |
| Applies to | Every kind of login | Token logins only. Session and basic logins hold every ability |

The two checks do not replace each other. A token with `orders:read` still cannot edit another user's post, because the gate decides that. A gate that allows the user does not let a token without `orders:read` through the `abilities` middleware. When both matter, use both.

`abilities` and `ability` are route middleware for token abilities. They are not methods of `Gate`. They differ only in how many of the listed abilities the token must hold:

| Middleware | Passes when the token holds |
| --- | --- |
| `abilities::<User>(["a", "b"])` | Every listed ability: `a` and `b` |
| `ability::<User>(["a", "b"])` | At least one listed ability: `a` or `b` |

## Where to use it

| Place | Tool | What it checks |
| --- | --- | --- |
| A whole controller or one route | `can` middleware | An ability without a resource, such as `view-admin` |
| A handler | `Authz<User>` extractor | Any ability, with or without a resource. A denial becomes a 403 |
| A handler that must not answer 403 | `Inject<Gate<User>>` and `allows_for` | Any ability. You choose the response, for example a 404 |
| A template | A `bool` you put in the view context | Which buttons and links to show. This is display only |
| A queue job or scheduled task | `Gate<User>` resolved from the container | Any ability, for a user the job loads itself |
| API routes with tokens | `abilities` and `ability` middleware | What the access token may do |
| Unit tests | The `Gate` itself | Rules, with no HTTP |

Hiding a button never protects an action. Check in the route or the handler as well.

## Quick start

1. Define the rules in `src/gate.rs` (see [Gate](#gate)).
2. Bind the gate once (see [Binding the gate](#binding-the-gate)).
3. Put the route behind `auth`, then check:
   - `#[middleware(can::<User>("view-admin"))]` for an ability without a resource;
   - `authz.authorize_for("edit-post", &post).await?` in the handler for an ability on a resource.

## Gate

A `Gate<U>` holds the rules of your application for users of type `U`: abilities you define, policies for resources, and `before` hooks. Nakara has no built-in roles or permissions. You decide what a user may do, and the gate asks your code.

Only authenticated users are checked. Every method takes the user, and a route that needs a login goes behind `auth` first.

```rust
use nakara::authorization::{Decision, Gate};

pub fn gate() -> Gate<User> {
    Gate::new()
        // Runs first. `Some(..)` decides, `None` continues.
        .before(|user: &User, _ability| user.is_admin.then(Decision::allow))
        // An ability without a resource.
        .define("view-dashboard", |user: &User| user.is_staff)
        // An ability on a resource. Return a bool or a Decision.
        .define("edit-post", |user: &User, post: &Post| {
            if post.user_id == user.id {
                Decision::allow()
            } else {
                Decision::deny_with("You can only edit your own posts")
            }
        })
        .policy(CommentPolicy)
}
```

Annotate the closure parameters (`user: &User`, `post: &Post`). The compiler needs them to tell the two forms of `define` apart, and it needs `user: &User` in `before` because `Gate::new()` does not know `U` yet. `Gate::<User>::new()` also works for `before`. Without them the compiler reports `type annotations needed`.

### Binding the gate

Every place that checks looks the gate up in the container, so bind it once. For an application that only serves HTTP, bind it in `src/kernel.rs`:

```rust
HttpKernel::new(app).bind(gate())
```

When a queue worker, the scheduler, or a console command also checks abilities, bind it from a provider instead. A provider runs in every process kind:

```rust
use nakara::core::{Provider, RegisterContext, Result};

pub struct AuthorizationProvider;

impl Provider for AuthorizationProvider {
    fn name(&self) -> &'static str {
        "authorization"
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        ctx.bind(crate::gate::gate());
        Ok(())
    }
}
```

Register it in `src/providers/mod.rs` with `Box::new(AuthorizationProvider)`. Bind the gate in one of the two places, not both.

### Checking

| Method | Result |
| --- | --- |
| `gate.allows(&user, "ability")` and `allows_for(&user, "ability", &resource)` | `bool` |
| `gate.denies(..)` and `denies_for(..)` | `bool`, the opposite |
| `gate.authorize(..)` and `authorize_for(..)` | `Ok(())`, or `Denied` with the message of the denial |
| `gate.inspect(..)` and `inspect_for(..)` | The `Decision`, with its message |

A check runs in this order and the first answer wins:

1. The `before` hooks, in the order added.
2. The ability defined with `define` under that name for that resource type.
3. The policy registered for that resource type.

A check that nothing answers is denied and logged at `warn` (target `nakara.authorization`), so a misspelled ability never opens access. A resource ability is never reached from a check without a resource, and an ability defined for `Post` does not answer for `Comment`.

The same name can be defined once without a resource and once per resource type. Defining the same name and type again replaces the first rule.

### Decisions

A rule returns a `bool` or a `Decision`:

| Value | Meaning |
| --- | --- |
| `true` or `Decision::allow()` | Allowed |
| `false` or `Decision::deny()` | Denied with the message `This action is unauthorized` |
| `Decision::deny_with("message")` | Denied with your message |

The message of a denial becomes the body of the 403 response, so it must not hold internal data.

### Policies

A policy groups the rules for one resource type. It receives the user, the action name, and the resource, and answers by action:

```rust
use nakara::authorization::{Decision, Policy, PolicyFuture};

struct CommentPolicy;

impl Policy<User, Comment> for CommentPolicy {
    fn check<'a>(&'a self, user: &'a User, action: &'a str, comment: &'a Comment) -> PolicyFuture<'a> {
        Box::pin(async move {
            match action {
                "view" => Decision::allow(),
                "update" | "delete" => (comment.user_id == user.id).into(),
                _ => Decision::deny(),
            }
        })
    }
}

// gate.allows_for(&user, "update", &comment).await
```

`check` is async, so a policy can query the database. Deny the actions the policy does not know. An ability defined with `define` for the same resource type and name wins over the policy.

### In a handler

With the `authorization-authentication` bridge, the `Authz<User>` extractor holds the gate and the authenticated user of the request:

```rust
use nakara::authorization::Authz;

#[put("/posts/{id}")]
async fn update(authz: Authz<User>, Path(id): Path<i64>) -> HttpResult<Json<Post>> {
    let post = Post::find(id).await?;
    authz.authorize_for("edit-post", &post).await?; // 403 when denied
    // ...
}
```

`Authz` has the same `allows`, `denies`, `authorize`, and `inspect` methods without the user argument. It uses the user that `auth` accepted, or authenticates with the default guard when the route has no `auth`. A request without a user gets 401. When no `Gate<User>` is bound, the response is 500.

A denial is `AuthError::Forbidden { message }`: status 403 and the code `E_AUTHORIZATION_FAILURE` (`AuthError::code()`). The body is `{"error":{"message":"..."}}` with the message of the denial.

### In a route

An ability that takes no resource can guard a route with the `can` middleware, after `auth`:

```rust
use nakara::authorization::can;

#[get("/dashboard")]
#[middleware(can::<User>("view-dashboard"))]
async fn dashboard() -> &'static str { "ok" }
```

It is named `can`, so a route can leave it out with `#[skip_middleware("can")]`. Without `auth`, it answers 401. Abilities on a resource are checked in the handler, because the resource is loaded there.

### Without a 403

`Authz` answers 403 when the check fails. To answer something else, inject the gate and read the result. This hides that a private post exists by answering 404 to everyone who may not see it:

```rust
use nakara::authentication::Auth;
use nakara::authorization::Gate;

#[get("/posts/{id}")]
async fn show(
    auth: Auth<User>,
    Inject(gate): Inject<Gate<User>>,
    Path(id): Path<i64>,
) -> HttpResult<Json<Post>> {
    let post = Post::find(id).await?.ok_or_else(|| HttpError::not_found("post not found"))?;
    let allowed = match auth.user().await? {
        Some(user) => gate.allows_for(&user, "view-post", &post).await,
        None => false,
    };
    if !allowed {
        return Err(HttpError::not_found("post not found"));
    }
    Ok(Json(post))
}
```

A route like this has no `auth`, so guests reach it. A guest has no user, so the handler decides what a guest may see.

### In a template

A template cannot call the gate. Check in the handler and pass the result:

```rust
let can_edit = match &me {
    Some(user) => gate.allows_for(user, "edit-post", &post).await,
    None => false,
};
ctx.insert("can_edit".into(), json!(can_edit));
```

```jinja
{% if can_edit %}<a href="/posts/{{ post.id }}/edit">Edit</a>{% endif %}
```

The edit route must still check `edit-post`. The template only decides what to show.

### In a queue job or scheduled task

Jobs and scheduled tasks have no request, so there is no `Authz` and no `auth`. Resolve the gate from the container and load the user yourself, for example from an id in the payload. The gate must be bound by a provider (see [Binding the gate](#binding-the-gate)):

```rust
use nakara::authorization::Gate;

fn handle<'a>(&'a self, payload: nakara::core::json::Value, container: &'a Container) -> JobFuture<'a> {
    Box::pin(async move {
        let gate = container.resolve::<Gate<User>>().map_err(|error| {
            JobError::new("gate_unavailable", "gate is not bound").with_source(error)
        })?;
        let user = /* load the user named in the payload */;
        let post = /* load the post named in the payload */;
        if gate.denies_for(&user, "edit-post", &post).await {
            return Ok(()); // the user may no longer do this; skip it
        }
        // ...
        Ok(())
    })
}
```

A scheduled task resolves it with `context.resolve::<Gate<User>>()?`. Decide whether a denied job should skip, fail, or retry. A retry does not help when the rule will deny again.

### In tests

A `Gate` is a plain value, so test the rules without HTTP:

```rust
#[tokio::test]
async fn authors_edit_only_their_own_posts() {
    let gate = gate();
    assert!(gate.allows_for(&author, "edit-post", &own_post).await);

    let denied = gate.authorize_for(&other, "edit-post", &own_post).await.unwrap_err();
    assert_eq!(denied.message(), "You can only edit your own posts");

    assert!(gate.denies(&author, "no-such-ability").await);
}
```

### When a check fails

| Symptom | Cause |
| --- | --- |
| `type annotations needed` in `define` or `before` | Annotate `user: &User` and `post: &Post`, or start with `Gate::<User>::new()` |
| A check is always denied and the log has `no ability or policy answers this check; denied` | The ability name is misspelled, or it is defined for another resource type. `allows` never reaches an ability defined for a resource, and an ability defined for `Post` does not answer for `Comment` |
| 500 with `Gate is not bound` | Bind the gate with `HttpKernel::bind` or a provider |
| 401 from `can` or `Authz` | No user. Put the route behind `auth` |
| 403 from `abilities` with `insufficient_scope` | The token lacks the ability. See [Token abilities](#token-abilities) |
| The job or task cannot resolve the gate | `HttpKernel::bind` binds only in the HTTP process. Bind it from a provider |

## Token abilities

A token is issued with a list of abilities. `*` grants all of them:

```rust
use nakara::authentication::Expires;

let tokens = auth.tokens().ok_or("not a token guard")?;
tokens.issue(user.id, "reporting", &["orders:read", "reports:export"], Expires::Default).await?;
```

The token issued by `attempt` and `login` is named `login` and carries `*`. Session logins and basic password logins are first-party and hold every ability. Abilities limit a token, but they never grant more than the user may do. Combine them with the gate checks above when both matter.

### Middleware

These check the token, not the `Gate`. For the user's rules, use `can` or `Authz` (see [Gate abilities and token abilities](#gate-abilities-and-token-abilities)).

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
    .routes(crate::controllers::routes())
    .routes(crate::modules::routes())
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
