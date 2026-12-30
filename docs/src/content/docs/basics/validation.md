---
title: Validation
description: Validate JSON and multipart request bodies, uploaded files, and database rules.
---

`nakara-validation` validates request input before your handler runs. Field rules come from the [`validator`](https://docs.rs/validator) crate. Nakara adds conditional rules, file rules for uploads, and `unique` and `exists` checks against the database.

## Installing

```bash
nakara add validation
```

`validation` has no config file. It adds `ValidationProvider` to `src/providers/mod.rs`, which only registers `make:validation`, and writes `src/validations/mod.rs`. The CLI also adds the bridge features that connect it to the other features you have:

| Feature | Adds | Turned on when |
| --- | --- | --- |
| `validation` | The `Validate` derive and the rule types | You choose it |
| `validation-http` | The `ValidJson<T>` extractor | `validation` and `http` are on |
| `validation-multipart` | The `ValidMultipart<T>` extractor and file rules | `validation` and `http` are on |
| `validation-session` | `ValidForm<T>` redirects back with the errors flashed | `validation` and `session` are on |
| `validation-database` | `unique` and `exists` rules | `validation` and `database` are on |

## Generating a validation

```bash
cargo run -- make:validation StorePost
```

This writes `src/validations/store_post.rs` with a `StorePost` struct that derives `Deserialize` and `Validate`, and declares it in `src/validations/mod.rs`. Keep one struct per file there, make its fields `pub`, and import it in the controller:

```rust
use crate::validations::store_post::StorePost;
```

Inside a module, choose where the file goes with `--single` or `--folder`. Create the module first with `make:module <module>`:

| Command | File |
| --- | --- |
| `make:validation --module blog --single` | `src/modules/blog/validation.rs`, with a struct named after the module |
| `make:validation StorePost --module blog --single` | The same file, with a struct named `StorePost`. When the file exists, the struct goes below the existing ones |
| `make:validation StorePost --module blog --folder` | `src/modules/blog/validations/store_post.rs` |

The module declares the file with a private `mod`, so controllers of the same module reach it as `super::validations::store_post::StorePost`. `--single` fails when the file already defines the same struct, and `--force` replaces the whole file. `--dry-run` only reports.

## Validating JSON

Derive `Deserialize` and `Validate`, then take `ValidJson<T>` in a handler:

```rust
use nakara::http::StatusCode;
use nakara::prelude::*;
use nakara::validation::{ValidJson, Validate};
use serde::Deserialize;

#[derive(Deserialize, Validate)]
pub struct StorePost {
    #[validate(length(min = 2, max = 120, message = "title must have 2 to 120 characters"))]
    title: String,
    #[validate(email)]
    author_email: String,
}

pub struct PostsController;

#[controller("/posts")]
impl PostsController {
    #[post("/")]
    async fn store(ValidJson(input): ValidJson<StorePost>) -> HttpResult<StatusCode> {
        // `input` passed every rule.
        Ok(StatusCode::CREATED)
    }
}
```

`ValidJson` requires `Content-Type: application/json`. It answers before the handler runs when the input is wrong:

| Problem | Status |
| --- | --- |
| Content type is not JSON | 415 |
| Body is missing or is not valid JSON for `T` | 400 |
| A rule fails | 422 |

## Validating an HTML form

Take `ValidForm<T>` instead of `Form<T>`. It parses the `application/x-www-form-urlencoded` body and validates it before the handler runs:

```rust
use nakara::validation::ValidForm;

#[post("/login")]
async fn login(auth: Auth<User>, ValidForm(input): ValidForm<LoginForm>) -> HttpResult<Response> {
    // `input` is valid here
}
```

When a rule fails and `validation-session` is on, the handler does not run. If the client is a browser page, the response is a `303` back to the page named by the `Referer` header, and the session flashes two keys for the next request:

| Key | Value |
| --- | --- |
| `errors` | Field to messages, the same map as the 422 body |
| `error` | One line, `field: message` joined with `; `, for a single alert |

The framework decides between a redirect and JSON from the request, not from the extractor:

| Request | Response when a rule fails |
| --- | --- |
| `Accept` names `text/html` and not JSON (a browser submitting a form) | `303` back, errors flashed |
| `Accept: application/json`, `*/*`, or none (`fetch`, `curl`) | 422 JSON |
| No session, no `Referer`, or `Referer` on another host | 422 JSON |

Only the path and query of `Referer` are used, so a form cannot redirect off the site. A wrong content type is 415 and an unreadable body is 400, as with `Form<T>`.

`ValidMultipart<T>` answers the same way. A plain `<form enctype="multipart/form-data">` gets the redirect back, and a `fetch` upload that sends `Accept: application/json` gets the 422 JSON. The CSRF token of a multipart form can be a `_token` text field or the `X-CSRF-Token` header.

`ValidForm<T>` also runs `unique` and `exists` rules when `validation-database` is on.

A browser sends every field of a form, so an empty box arrives as `""`. For a field that may stay empty, such as a password that is only changed when typed, read it with `blank_is_none`. A blank or empty value becomes `None`, and any other value is trimmed:

```rust
use nakara::validation::blank_is_none;

#[derive(Deserialize, Validate)]
struct Update {
    #[serde(default, deserialize_with = "blank_is_none")]
    #[validate(length(min = 8))]
    password: Option<String>,
}
```

Validation runs before the handler body, so a handler that must check permission first (for example `authorize_for`) should keep `Form<T>` and call `validate()` itself.

## Error response

A failed rule returns 422 with the messages of every failing field:

```json
{
  "message": "validation failed",
  "errors": {
    "title": ["title must have 2 to 120 characters"],
    "author_email": ["email"]
  }
}
```

Each field holds a list of messages. A rule without `message = "..."` reports its rule code, such as `email` or `length`. Nested structs and lists produce nested objects.

## Field rules

Every rule of `validator` works in `#[validate(...)]`, for example `length`, `range`, `email`, `url`, `regex`, `contains`, `must_match`, `custom`, and `nested`. See the [`validator` documentation](https://docs.rs/validator) for the full list. `nakara::validation::validator` re-exports the crate.

## Conditional rules

Nakara adds three rules that depend on other fields:

```rust
#[derive(Deserialize, Validate)]
pub struct UpdateArticle {
    status: String,
    attachment: Option<String>,

    // Required when `status` is "published".
    #[validate(required_if("status", "published", message = "published articles need a description"))]
    description: Option<String>,

    // Required when `attachment` is present.
    #[validate(required_with("attachment", message = "add a caption with every attachment"))]
    attachment_caption: Option<String>,

    // Checked only when present.
    #[validate(sometimes, email)]
    contact_email: Option<String>,
}
```

A value counts as present when it is `Some(..)`, a string that is not blank, a list that is not empty, `true`, or any number.

## Uploads

`ValidMultipart<T>` parses a `multipart/form-data` body and validates it. Text fields are mapped by name. Fields of type `File` (an uploaded file) and `Vec<File>` take their rules from `file(...)` and `files(...)`:

```rust
use nakara::http::StatusCode;
use nakara::prelude::*;
use nakara::validation::{File, ValidMultipart, Validate};

#[derive(Validate)]
pub struct UploadAvatar {
    display_name: String,
    tags: Vec<String>,
    #[validate(file(
        required,
        max_size = 2_000_000,
        mime = ["image/png", "image/jpeg"],
        extensions = ["png", "jpg", "jpeg"],
        image,
        message = "avatar must be a PNG or JPEG image up to 2 MB"
    ))]
    avatar: File,
    #[validate(files(max_count = 4, image))]
    gallery: Vec<File>,
}

#[post("/avatar")]
async fn upload(ValidMultipart(input): ValidMultipart<UploadAvatar>) -> HttpResult<StatusCode> {
    let bytes = input.avatar.len();
    Ok(StatusCode::NO_CONTENT)
}
```

| Option | Meaning |
| --- | --- |
| `required` | The field must contain a file |
| `max_size = n` | Maximum size of each file, in bytes |
| `max_count = n` | Maximum number of files (`files` only) |
| `mime = [...]` | Allowed declared content types |
| `extensions = [...]` | Allowed file name extensions |
| `image` | The bytes must start with a real image signature, so a renamed binary is rejected |
| `message = "..."` | Message used for any failure of this field |

`mime` and `extensions` check what the client declares. `image` checks the content itself.

A text field that holds a list (`tags: Vec<String>`) accepts a repeated field or a single JSON value such as `["rust","web"]`. The request body limit of the server applies before parsing, and files are kept in memory.

To read a multipart body without rules, call `nakara::http::multipart_data(&headers, &body)`. It returns `MultipartData` with `text`, `texts`, `file`, and `files`.

## Database rules

With `validation-database`, `unique` and `exists` query the default database connection:

```rust
#[derive(Deserialize, Validate)]
pub struct Register {
    #[validate(email, unique(table = "users", column = "email", message = "email is taken"))]
    email: String,
    #[validate(exists(table = "roles", column = "id", message = "role is invalid"))]
    role_id: i64,
}
```

`ValidJson` runs these checks after the field rules pass. A failure is a 422 with the same error shape.

### Ignoring the current record

When you update a record, `unique` must skip the record itself. `ignore = "<route parameter>:<type>"` reads the ID from the route:

```rust
#[derive(Deserialize, Validate)]
pub struct UpdateUser {
    #[validate(unique(table = "users", column = "email", ignore = "user_id:i64"))]
    email: String,
}

#[put("/users/{user_id}")]
async fn update(ValidJson(input): ValidJson<UpdateUser>) -> HttpResult<StatusCode> {
    Ok(StatusCode::NO_CONTENT)
}
```

The ignored column defaults to `id`; set another with `ignore_column = "uuid"`. Supported parameter types are `string`, `i64`, `u32`, `uuid`, and `ulid`.

### Outside HTTP

Database rules also work in jobs and commands. Run the field rules with `validate()`, then the database rules with `validate_database()`:

```rust
use nakara::validation::{DatabaseValidate, ValidationDatabaseService, Validate};

input.validate()?;
let database = container.resolve::<ValidationDatabaseService>()?;
input
    .validate_database()
    .ignore("id", user_id)
    .check_with(&*database.0)
    .await?;
```

The database provider binds `ValidationDatabaseService`. To validate against another store, implement the `ValidationDatabase` trait and bind your own service.
