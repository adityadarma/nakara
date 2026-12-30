---
title: Requests and Responses
description: Read request data with extractors, return responses, and understand the JSON error format.
---

Handlers receive request data through extractors and return any type that implements `IntoResponse`. Both are server-neutral: the same handler runs on the Axum and Actix adapters.

## Extractors

An extractor is a handler argument. A handler takes up to eight of them, and each one can reject the request before the handler runs.

| Extractor | Reads | Rejection |
| --- | --- | --- |
| `Json<T>` | JSON body into `T: Deserialize` | 415 when `Content-Type` is not `application/json` or `*+json`; 400 for a missing or invalid body |
| `Form<T>` | `application/x-www-form-urlencoded` body into `T` | 415 for another content type; 400 for an invalid body |
| `Query<T>` | The query string into `T: Deserialize` | 400 `invalid query string` |
| `Path<T>` | The single route parameter, parsed with `FromStr` | 400 `invalid route parameter` |
| `RouteParams` | Every route parameter, in declaration order | Never |
| `Inject<T>` | A service from the container, as `Arc<T>` | 500 when `T` is not bound |
| `State<T>` | A clone of a container value `T: Clone` | 500 when `T` is not bound |
| `Extension<T>` | A request extension set by middleware, cloned | 500 when it is missing |

Packages add their own extractors:

| Extractor | Package | Reads |
| --- | --- | --- |
| `ValidJson<T>`, `ValidMultipart<T>` | `nakara::validation` | Validated JSON or multipart input ([Validation](/basics/validation/)) |
| `CurrentUser<U>`, `GuardUser<G, U>`, `Auth<U>` | `nakara::authentication` | The authenticated user or the auth handle ([Authentication](/security/authentication/)) |
| `Session`, `CsrfToken` | `nakara::session` | The current session and its CSRF token ([Sessions and CSRF](/security/sessions/)) |

`Json` and `Inject` are in `nakara::prelude`. Import the others from `nakara::http`:

```rust
use nakara::http::{Form, RouteParams, State, StatusCode};
use nakara::prelude::*;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct NewComment {
    body: String,
}

pub struct CommentsController;

#[controller("/posts")]
impl CommentsController {
    #[post("/{post}/comments")]
    async fn store(
        params: RouteParams,
        Inject(comments): Inject<CommentService>,
        Json(input): Json<NewComment>,
    ) -> HttpResult<StatusCode> {
        let post = params.get("post").unwrap_or_default();
        comments.add(post, &input.body).await.map_err(HttpError::internal)?;
        Ok(StatusCode::CREATED)
    }

    #[post("/{post}/comments/form")]
    async fn store_form(Form(input): Form<NewComment>) -> HttpResult<StatusCode> {
        Ok(StatusCode::CREATED)
    }
}
```

### Request body limit

The adapter buffers the whole body before the handler runs. Bodies over `DEFAULT_BODY_LIMIT` (2 MiB, `nakara::http::contract::DEFAULT_BODY_LIMIT`) are rejected by the adapter. File uploads are kept in memory and fall under the same limit.

### Multipart

`ValidMultipart<T>` from `nakara-validation` is the usual way to accept uploads. To read a multipart body without rules, parse it yourself with `nakara::http::multipart_data`:

```rust
use nakara::http::multipart_data;

let data = multipart_data(&headers, &body).map_err(|error| HttpError::BadRequest(error.message().into()))?;
let title = data.text("title");
let tags = data.texts("tags");
if let Some(file) = data.file("avatar") {
    let name = file.file_name.as_deref();
    let size = file.len();
    let extension = file.extension();
}
```

`UploadedFile` has `field_name`, `file_name`, `content_type`, and `bytes`. Text parts must be UTF-8.

### Query strings and headers

`Query<T>` reads the query string into `T: Deserialize`, for example a search form sent with `method="get"`:

```rust
use nakara::http::Query;

#[derive(Deserialize)]
struct Search {
    q: Option<String>,
    page: Option<u32>,
}

#[get("/posts")]
async fn index(Query(search): Query<Search>) -> HttpResult<Response> { /* ... */ }
```

A missing query reads as empty, so a struct of `Option` fields still extracts. A value that does not fit `T` is a 400 `invalid query string`.

Headers are on `RequestParts` too. To read them, or to build another extractor, implement `FromRequestParts<Container>`:

```rust
use std::{future::Future, pin::Pin};

use nakara::core::Container;
use nakara::http::contract::{FromRequestParts, RequestParts};
use nakara::prelude::*;

pub struct UserAgent(pub String);

impl FromRequestParts<Container> for UserAgent {
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        _container: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            let value = parts.headers.get("user-agent").and_then(|value| value.to_str().ok());
            Ok(Self(value.unwrap_or_default().to_owned()))
        })
    }
}
```

Any type that implements `FromRequestParts<Container>` with a `Rejection` that implements `IntoResponse` can be a handler argument. The buffered body is available in the extensions as `nakara::http::contract::Body`.

### Client address

The built-in adapters put the socket's IP address in the request extensions as `ClientAddress`:

```rust
use nakara::http::{ClientAddress, Extension};

#[get("/whoami")]
async fn whoami(Extension(ClientAddress(ip)): Extension<ClientAddress>) -> String {
    ip
}
```

Nothing reads `X-Forwarded-For`. Behind a reverse proxy, add a middleware that trusts your proxy and replaces this extension.

## Responses

| Return type | Response |
| --- | --- |
| `JsonResponse` | A JSON body with the status you pick, `application/json` |
| `Json<T>` | 200, `application/json` |
| `String`, `&'static str` | 200, `text/plain; charset=utf-8` |
| `StatusCode` | That status with an empty body |
| `(StatusCode, T)` | `T`'s response with another status |
| `Html` | 200, `text/html; charset=utf-8` (from `nakara::view`, see [Views](/basics/views/)) |
| `HttpResult<T>` | `T`'s response, or the error response |
| `Response` (`HttpResponse`) | Sent as it is |

```rust
#[post("/")]
async fn store(Json(input): Json<NewTodo>) -> HttpResult<(StatusCode, Json<Todo>)> {
    let todo = Todo::create(input).await.map_err(HttpError::internal)?;
    Ok((StatusCode::CREATED, Json(todo)))
}
```

### JSON and HTML responses

Return `JsonResponse` from handlers that answer with JSON, and `Response` from handlers that answer with HTML or a redirect. Both work inside `HttpResult`:

```rust
use nakara::http::JsonResponse;

#[get("/")]
async fn index() -> HttpResult<JsonResponse> {
    Ok(JsonResponse::ok(Todo::all().await?))
}

#[post("/")]
async fn store(Json(input): Json<NewTodo>) -> HttpResult<JsonResponse> {
    Ok(JsonResponse::created(Todo::create(input).await?))
}
```

| Constructor | Response |
| --- | --- |
| `JsonResponse::ok(data)` | 200 |
| `JsonResponse::created(data)` | 201 |
| `JsonResponse::no_content()` | 204, empty body |
| `JsonResponse::new(status, data)` | Any status |

A body that cannot be serialized becomes the JSON 500 of `HttpError::Internal`. `JsonResponse` dereferences to the response, so `headers_mut()` adds headers, as `apply_cookies` does after a login.

Use `HttpResult` for every handler. `?` converts `AuthError`, `SessionError`, validation errors, and database errors into `HttpError`, and the framework writes the error response. `HttpError::with_headers` adds headers to an error response. An `AuthError` keeps its `WWW-Authenticate` and `Retry-After` headers this way.

### Headers and redirects

Start from any response and change its headers:

```rust
use nakara::http::contract::{HeaderValue, header};
use nakara::http::{IntoResponse, Response, StatusCode};

#[post("/logout")]
async fn logout() -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    response
        .headers_mut()
        .insert(header::LOCATION, HeaderValue::from_static("/login"));
    response
}
```

For the common `303 See Other` after a form post, use `redirect`:

```rust
use nakara::http::{Response, redirect};

#[post("/logout")]
async fn logout() -> Response {
    redirect("/login")
}
```

A location that is not a valid header value becomes a generic 500. Use `302 Found` or `307 Temporary Redirect` with the manual form above. For a dynamic location in that form, build the value with `HeaderValue::from_str(&url)` and handle its error.

## Errors

Return `HttpError` from a handler, usually through `HttpResult<T>` and `?`. Every variant except `Validation` renders the same JSON shape:

```json
{ "error": { "message": "todo not found" } }
```

| Variant | Status |
| --- | --- |
| `HttpError::BadRequest(msg)` or `HttpError::bad_request(msg)` | 400 |
| `HttpError::Unauthorized(msg)` or `HttpError::unauthorized(msg)` | 401 |
| `HttpError::Forbidden(msg)` or `HttpError::forbidden(msg)` | 403 |
| `HttpError::NotFound(msg)` or `HttpError::not_found(msg)` | 404 |
| `HttpError::Conflict(msg)` or `HttpError::conflict(msg)` | 409 |
| `HttpError::UnsupportedMediaType(msg)` | 415 |
| `HttpError::Validation(errors)` | 422 |
| `HttpError::TooManyRequests(msg)` | 429 |
| `HttpError::Internal(msg)` or `HttpError::internal(err)` | 500 |

`Validation` renders the validation shape:

```json
{ "message": "validation failed", "errors": { "title": ["title is required"] } }
```

### Errors converted by `?`

A handler that returns `HttpResult<T>` does not build these errors by hand. `?` converts the error of a package into the `HttpError` of its kind, and the framework writes the response:

| Error | Becomes | Status |
| --- | --- | --- |
| `DatabaseError::NotFound` (`find_or_fail`, `first_or_fail`, `one_or_fail`) | `HttpError::NotFound("not found")` | 404 |
| `DatabaseError::UniqueViolation` | `HttpError::Conflict("already exists")` | 409 |
| `DatabaseError::ForeignKeyViolation` | `HttpError::Conflict("conflicts with related records")` | 409 |
| Any other `DatabaseError` | `HttpError::Internal` | 500 |
| `AuthError` | The variant of its kind, with `WWW-Authenticate` or `Retry-After` when it has one | 401, 403, 429 |
| `SessionError`, `FrameworkError` | `HttpError::Internal` | 500 |

The database messages are fixed. They never name the table, constraint, or query. The database conversion needs the `database-http` feature.

```rust
#[get("/posts/{id}")]
async fn show(Path(id): Path<i64>) -> HttpResult<JsonResponse> {
    let post = Post::query()?.find_or_fail(id).await?; // 404 when missing
    Ok(JsonResponse::ok(post.to_json()))
}
```

### Internal errors

`HttpError::internal(error)` turns any `Display` error into a 500. The client only sees `{"error":{"message":"internal server error"}}`. The cause is redacted and logged at `error` with the request's correlation ID, so you can find it from the `x-request-id` response header.

```rust
#[get("/{id}")]
async fn show(Path(id): Path<i64>) -> HttpResult<Json<Todo>> {
    let todo = Todo::find(id)
        .await
        .map_err(HttpError::internal)?
        .ok_or_else(|| HttpError::not_found("todo not found"))?;
    Ok(Json(todo))
}
```

A `FrameworkError` converts into `HttpError::Internal` with `?`. Messages of the other variants are sent to the client as written, so never put secrets or internal details in them.

### Panics

A handler or middleware that panics does not drop the connection. The framework catches the panic and answers `HttpError::Internal`: a 500 with `{"error":{"message":"internal server error"}}`. The panic message is redacted and logged at `error`, and the client never sees it. The server keeps serving other requests.

The catch sits around the routes, inside the global middleware of `HttpKernel::middleware`. A middleware that rewrites error responses therefore sees a panic as an ordinary 500. A panic in a global middleware is caught by an outer layer, and global middleware does not see that response.

A panic that aborts (`panic = "abort"` in the release profile) cannot be caught, and the process ends. Use the default `unwind`.

## Request ID header

Every response carries an `x-request-id` header. When the request sent a valid `x-request-id` (1 to 128 ASCII letters, digits, `.`, `_`, or `-`), that value is reused; otherwise a UUID v4 is created. The constant is `nakara::http::REQUEST_ID_HEADER`. See [Logging](/basics/logging/).
