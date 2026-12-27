---
title: Views
description: Render MiniJinja templates to strings or HTML responses.
---

`nakara-view` renders templates with [MiniJinja](https://docs.rs/minijinja). It works in every process kind, so a queue job or console command can render an email body without HTTP.

## Installing

```bash
nakara add view
```

This enables the `view` feature, writes `src/config/view.rs`, registers `ViewProvider` in `src/providers/mod.rs`, and adds two lines to `.env.example`:

```dotenv
VIEW_PATH=views
VIEW_EXTENSION=html
```

When the application also serves HTTP, the CLI adds the `view-http` bridge feature. That feature provides the `Html` response type and the `Views` extractor for handlers.

## Configuration

```rust
use nakara::core::env::{self, EnvError};
use nakara::view::ViewConfig;

pub fn view() -> Result<ViewConfig, EnvError> {
    Ok(ViewConfig {
        path: env::string("VIEW_PATH").into(),
        extension: env::string("VIEW_EXTENSION").into(),
    })
}
```

| Variable | Default | Meaning |
| --- | --- | --- |
| `VIEW_PATH` | `views` | Template directory, relative to the working directory |
| `VIEW_EXTENSION` | `html` | File extension added to template names. 1 to 16 characters of `a-z` or `0-9`, without a dot |

MiniJinja chooses auto-escaping from the extension: `html`, `htm`, and `xml` are HTML-escaped, and other extensions are not.

## Template names

Template names use dots as folder separators. With the defaults, `emails.welcome` reads `views/emails/welcome.html`.

Each segment may only contain `a-z A-Z 0-9 _ -`. Names such as `../secret`, `a/b`, or `a..b` are rejected with `ViewErrorKind::InvalidName`, so a name can never leave the template directory.

## Rendering in a handler

Inject the `ViewManager` and return `Html`:

```rust
use nakara::prelude::*;
use nakara::view::{Html, ViewManager};
use nakara::core::json::json;

pub struct HomeController;

#[controller("/")]
impl HomeController {
    #[get("/")]
    async fn index(Inject(views): Inject<ViewManager>) -> HttpResult<Html> {
        views.html("home", json!({ "title": "Nakara" }))
    }
}
```

`ViewManager::html` sets `Content-Type: text/html; charset=utf-8`. A render failure becomes a generic 500 response, and the cause is logged.

## Shared data

Most pages need the same values: the current user, the CSRF token, flash messages. Add them once with `ViewProvider::share`, and every page rendered through the `Views` extractor receives them.

`Views` replaces `Inject<ViewManager>` in a handler. `views.response(name, data)` returns a `200` HTML response, and `data` is a JSON object or `()`:

```rust
use nakara::core::json::json;
use nakara::prelude::*;
use nakara::view::Views;

#[get("/")]
async fn home(views: Views) -> HttpResult<Response> {
    views.response("home", json!({ "posts": posts }))
}
```

For another status, wrap the response: `(StatusCode::UNPROCESSABLE_ENTITY, views.response("form", data)?)`. `views.html(name, data)` returns `Html` when you want the body type itself.

A composer is a function from the request parts and the container to a JSON object. Register it on the provider:

```rust
use nakara::core::Container;
use nakara::core::json::json;
use nakara::http::contract::{FromRequestParts, RequestParts};
use nakara::session::Session;
use nakara::view::ComposerFuture;

pub fn shared<'a>(parts: &'a mut RequestParts, container: &'a Container) -> ComposerFuture<'a> {
    Box::pin(async move {
        let session = Session::from_request_parts(parts, container).await?;
        Ok(json!({
            "csrf": session.token(),
            "status": session.get::<String>("status"),
        }))
    })
}
```

```rust
Box::new(ViewProvider::new().share(shared)),
```

Rules:

- A composer runs once per request, before the handler, and only for handlers that take `Views`. A composer that fails returns its error as the response.
- Composers run in the order of `share` calls. A later key replaces an earlier one, and the data a handler passes replaces a shared key of the same name.
- The shared value and the handler data must be JSON objects. Anything else becomes a generic 500.
- `View::render`, `View::html`, and `ViewManager::render` have no request, so they do not receive shared data. Use them for jobs, commands, and mail, and pass every value yourself.

## Rendering without injection

The `View` facade uses the default manager, like `Db` for the database:

```rust
use nakara::view::View;
use nakara::core::json::json;

let body = View::render("emails.welcome", json!({ "name": "Ana" }))?;
let exists = View::exists("emails.welcome");
let page = View::html("home", json!({}))?; // view-http, for handlers
let same = nakara::view::render("emails.welcome", json!({ "name": "Ana" }))?;
```

`View` uses the manager of the container running the current task (an HTTP request, job, scheduled task, or command). Outside such a task it falls back to the manager of the last `ViewProvider` that booted. Before any `ViewProvider` has booted, it returns `ViewErrorKind::Unavailable`.

:::caution
`tokio::spawn` does not carry the task scope. Wrap spawned work with `container.scoped(..)` if it renders views.
:::

## Layouts

Use MiniJinja inheritance. Inside templates, refer to files by their full name with the extension:

```jinja
{# views/layout.html #}
<!doctype html>
<title>{% block title %}{{ title }}{% endblock %}</title>
<main>{% block body %}{% endblock %}</main>
```

```jinja
{# views/home.html #}
{% extends "layout.html" %}
{% block body %}<h1>Welcome to {{ title }}</h1>{% endblock %}
```

## Filters, functions, and globals

Configure the MiniJinja environment through the provider in `src/providers/mod.rs`:

```rust
Box::new(ViewProvider::new().configure(|env| {
    env.add_global("app_name", "Nakara");
    env.add_filter("shout", |value: String| format!("{value}!"));
})),
```

`nakara::view::minijinja` re-exports the MiniJinja crate for the types you need.

## Templates in memory

`ViewManagerBuilder::template` registers a template from a string. A template in memory wins over a file with the same name, which is useful in tests:

```rust
use nakara::view::{ViewConfig, ViewManager};

let views = ViewManager::builder(ViewConfig::default())
    .template("greeting", "Hello {{ name }}")
    .build()?;
assert_eq!(views.render("greeting", nakara::core::json::json!({ "name": "Ana" }))?, "Hello Ana");
```

To use `View` with a container you built by hand, register the scope yourself:

```rust
use nakara::core::TaskScopes;
use nakara::view::ViewScope;

container.bind(TaskScopes::new().with(ViewScope::new(manager)));
```

## Errors and caching

Error messages name the template and the problem, and never include context values.

Templates are loaded from disk on first use and cached by MiniJinja. Restart the process after you change a template file.
