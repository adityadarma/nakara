---
title: Relationships
description: Declare belongs-to, has-one, has-many, many-to-many, and has-many-through relations and preload them.
---

Relations are declared on fields of a [model](/database/models/). The derive generates a method with the field's name that returns the relation, and you load it with `preload`. Nothing is loaded lazily, so a relation is never fetched by accident inside a loop.

## Declaring relations

Each relation field has the type `Loaded<..>` and one relation attribute:

| Attribute | Field type | Meaning |
| --- | --- | --- |
| `#[belongs_to(Target)]` | `Loaded<Option<Target>>` | This row holds the foreign key |
| `#[has_one(Target)]` | `Loaded<Option<Target>>` | One target row points to this row |
| `#[has_many(Target)]` | `Loaded<Vec<Target>>` | Many target rows point to this row |
| `#[many_to_many(Target, junction = "table")]` | `Loaded<Vec<Target>>` | Linked through a junction table |
| `#[many_through(Target, through = Middle)]` | `Loaded<Vec<Target>>` | Reached through an intermediate model |

The derive checks the field type at compile time. A field may carry only one relation attribute.

```rust
use nakara::database::{Loaded, Model};

#[derive(Clone, Debug, Model)]
#[model(table = "users", inputs = "prefixed")]
pub struct User {
    pub id: i64,
    pub name: String,

    #[has_many(Post)]
    pub posts: Loaded<Vec<Post>>,
    #[has_one(Profile)]
    pub profile: Loaded<Option<Profile>>,
    #[many_to_many(Role, junction = "user_roles")]
    pub roles: Loaded<Vec<Role>>,
    #[many_through(Comment, through = Post)]
    pub comments: Loaded<Vec<Comment>>,
}

#[derive(Clone, Debug, Model)]
#[model(table = "posts", inputs = "prefixed")]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub title: String,

    #[belongs_to(User)]
    pub user: Loaded<Option<User>>,
    #[has_many(Comment)]
    pub comments: Loaded<Vec<Comment>>,
}
```

Relation fields are not columns. They are left out of the generated `Create` and `Update` inputs and start empty.

## Key conventions

| Relation | Foreign key default | Other key default |
| --- | --- | --- |
| `belongs_to` | `<field name>_id` on this table | `id` on the target (`owner_key`) |
| `has_one`, `has_many` | `<singular owner table>_id` on the target | `id` on this table (`local_key`) |
| `many_to_many` | `<singular owner table>_id` in the junction | `<singular target table>_id` in the junction (`related_key`) |
| `many_through` | `<singular middle table>_id` on the target | `<singular owner table>_id` on the middle table |

Override any key when the schema differs:

```rust
#[belongs_to(User, foreign_key = "author_id", owner_key = "uuid")]
pub author: Loaded<Option<User>>,

#[has_many(Comment, foreign_key = "article_ref", local_key = "uuid")]
pub comments: Loaded<Vec<Comment>>,
```

### Many-to-many

The junction table is always required, because no naming convention works for every application:

```rust
#[many_to_many(
    Role,
    junction = "account_roles",
    foreign_key = "account_ref",
    local_key = "uuid",
    related_key = "role_ref",
    related_local_key = "uuid",
)]
pub roles: Loaded<Vec<Role>>,
```

- `foreign_key`: junction column that points to this model
- `local_key`: column of this model it matches
- `related_key`: junction column that points to the target
- `related_local_key`: column of the target it matches

### Has-many-through

`#[many_through(Comment, through = Post)]` loads the comments of every post of a user. The keys are `through_foreign_key` and `through_local_key` (between the owner and the middle model), and `foreign_key` and `local_key` (between the middle model and the target).

## Preloading

Pass the generated relation methods to `preload`. Each relation runs one extra query for all parents together:

```rust
use nakara::database::{Model, PreloadExt};

let users = User::query()?
    .preload(User::posts())
    .preload(User::roles())
    .get()
    .await?;

for user in &users {
    let posts = user.posts.get().unwrap(); // &Vec<Post>
}
```

`preload` works on `find()` queries too: `User::find()?.preload(User::posts()).all(&db)`.

### Reading loaded values

`Loaded<T>` tells you whether a relation was loaded:

| Method | Returns |
| --- | --- |
| `get()` | `Some(&T)` when loaded, `None` when not preloaded |
| `get_mut()` | `Some(&mut T)` when loaded |
| `is_loaded()` | `bool` |
| `take()` / `into_inner()` | The loaded value, moved out |

For `belongs_to` and `has_one`, `get()` returns `Some(&None)` when the relation was loaded but no related row exists.

### Constraining a preload

```rust
let users = User::query()?
    .preload(
        User::posts()
            .where_equal("published", true)?
            .order_by("created_at", nakara::database::Order::Desc)?
            .with_trashed(),
    )
    .get()
    .await?;
```

- `where_equal(column, value)` and `order_by(column, order)` add simple constraints.
- `constrain(|query| ...)` takes any model query condition.
- `with_trashed()` and `only_trashed()` control soft-deleted related rows.
- `preload_nested(relation)` loads a relation of the related model, for example the comments of each post.

Constraints combine, so each call adds to the previous ones.

:::caution
A `limit` in a preload constraint applies to the whole relation query, not to each parent. It does not mean "10 posts per user".
:::

### Counting related rows

`count_into` counts related rows with one grouped query, without loading them. Store the count in a `#[column(relation)]` field:

```rust
#[derive(Clone, Debug, Model)]
#[model(table = "users")]
pub struct User {
    pub id: i64,
    #[has_many(Post)]
    pub posts: Loaded<Vec<Post>>,
    #[column(relation)]
    pub post_count: Loaded<i64>,
}

let users = User::query()?
    .preload(User::posts().count_into(|user, count| user.post_count = count.into()))
    .get()
    .await?;
```

`count_into` works on `has_many` and `many_to_many` relations. A constraint set before it filters the counted rows.

## Avoiding N+1 queries

Loading a relation inside a loop runs one query per parent. Use `preload` instead, and run requests or tests inside a `QueryObserver` to catch repeated queries. See [Query observability](/database/getting-started/#query-observability).
