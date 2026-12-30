---
title: Error Responses
description: What the framework answers for each error status, how a browser gets a page, and how the application changes the JSON or the page.
---

Every error the framework makes goes through one place. The framework always builds the raw JSON, and the application changes it only when it wants a different shape.

## The raw JSON

| Status | Raised by | Body |
| --- | --- | --- |
| 400 | `HttpError::BadRequest`, a body or route parameter that cannot be read | `{"error":{"message":"..."}}` |
| 401 | `HttpError::Unauthorized`, a guard that finds no user | `{"error":{"message":"..."}}` |
| 403 | `HttpError::Forbidden`, a failed authorization check | `{"error":{"message":"..."}}` |
| 404 | `HttpError::NotFound`, a URL without a route | `{"error":{"message":"..."}}` |
| 405 | A route that does not accept the method. `Allow` lists the methods | `{"error":{"message":"..."}}` |
| 409 | `HttpError::Conflict` | `{"error":{"message":"..."}}` |
| 413 | A body over the 2 MiB limit | `{"error":{"message":"request body too large"}}` |
| 415 | `HttpError::UnsupportedMediaType` | `{"error":{"message":"..."}}` |
| 422 | `HttpError::Validation`, a failed `ValidJson`, `ValidForm` or `ValidMultipart` | `{"message":"validation failed","errors":{"field":["..."]}}` |
| 429 | `HttpError::TooManyRequests`. `Retry-After` is set by `throttle` | `{"error":{"message":"..."}}` |
| 500 | `HttpError::Internal`, or a panic in a handler or middleware | `{"error":{"message":"internal server error"}}` |

The message of a 500 never holds the cause. The cause goes to the log, with credentials redacted.

## Browsers get a page

A request whose `Accept` header names `text/html` and not JSON, as a browser sends it, gets an HTML page for the same status. `fetch`, `curl` and API clients send `*/*` or JSON and get the JSON.

The built-in pages are one file per status in `crates/http/src/error_pages/`: `400`, `401`, `403`, `404`, `405`, `409`, `429`, `500`, `503` and `504`. Any other status, such as 415 or 422, uses a generic page with the status and its name.

## Your own page

With the `view` feature, a template named `views/errors/<status>.html` replaces the built-in page of that status. The other statuses keep the built-in pages. The template receives `status` and `message`:

```html
{# views/errors/404.html #}
<!doctype html>
<title>{{ status }}</title>
<h1>{{ status }}</h1>
<p>{{ message }}</p>
<a href="/">Back to the home page</a>
```

The template renders without the shared data of `Views` (`auth`, `csrf`), because no handler ran. A template that extends `layout.html` works only when the layout guards that data, for example `{% if auth and auth.user %}`. When the template fails to render, the built-in page is sent.

## Your own JSON

`HttpKernel::error_json` takes one function. It receives the raw error and returns the body to send. The status code stays as it is.

```rust
use nakara::core::json::json;

pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        .error_json(|error| {
            json!({
                "success": false,
                "code": error.status.as_u16(),
                "message": error
                    .body
                    .pointer("/error/message")
                    .or_else(|| error.body.get("message")),
                "errors": error.body.get("errors"),
            })
        })
}
```

`ErrorInfo` has the `status`, the raw `body`, the `method` and the `path` of the request.

The function runs for every error JSON, including a 404 for a missing route, a 413 from the adapter and a 500 from a panic. It does not run for the HTML page.

## Errors of a service

A service holds the business rules and should not name a status or build a response. `nakara::error::AppError` (feature `http`) is the error type for it. A service returns `Result<T, AppError>`, and `?` in a controller turns it into an `HttpError`, so the framework answers it as in the table above.

| Variant | Status | Message |
| --- | --- | --- |
| `AppError::not_found(msg)` | 404 | Sent to the client |
| `AppError::forbidden(msg)` | 403 | Sent to the client |
| `AppError::conflict(msg)` | 409 | Sent to the client |
| `AppError::internal(err)` | 500 | Logged with credentials redacted, never sent |
| `AppError::Database(error)` | 404 for a missing record, 409 for a unique or foreign-key violation, else 500 | Fixed text, never the table or query. Needs `database-http` |
| `AppError::Auth(error)` | 401, 403 or 429, by the kind of failure | Needs `authentication` |

`?` converts a `DatabaseError` or an `AuthError` into `AppError` by itself. `AppError::not_found_or(error, msg)` is for a lookup: a missing record becomes a 404 with `msg`, and any other database failure stays a `Database` error, so a broken connection is not reported as a 404.

```rust
use nakara::error::AppError;

pub async fn open(me: &User, id: i64) -> Result<Outlet, AppError> {
    let outlet = Outlet::find_in(me.tenant_id, id)
        .await
        .map_err(|error| AppError::not_found_or(error, "outlet not found"))?;
    if !me.may_see_outlet(outlet.id) {
        return Err(AppError::forbidden("this outlet is not yours"));
    }
    Ok(outlet)
}

// In a controller, `?` turns the `AppError` into an `HttpError`.
let outlet = open(&me, id).await?;
```

`AppError` is `#[non_exhaustive]`, so a `match` outside the framework needs a `_` arm. A page can catch `AppError::Conflict` to flash the message and redirect, and return any other error to the framework.

## What stays untouched

- A response that a handler builds itself, with its own status and body, is never changed.
- A middleware that rewrites the body of an error keeps its body. The hook and the page apply only to a body the framework made.
- Headers such as `Retry-After`, `Allow` and `WWW-Authenticate` stay.
