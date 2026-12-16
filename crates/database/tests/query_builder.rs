extern crate nakara_database as nakara;

use nakara_database::{
    ColumnTrait, Comparison, Cond, Conditions, ConnectionConfig, Database, DatabaseDriver,
    DatabaseModel, DatabaseResult, FromQueryResult, Loaded, Model, ModelHooks, OnConflict, Order,
    Original, PageRequest, PreloadExt, QueryBuilder, QueryChain, QueryValue, connect_pool,
};

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "users", inputs = "prefixed")]
struct User {
    id: i64,
    name: String,
    status: String,
    created_at: i64,
    #[has_many(Post)]
    posts: Loaded<Vec<Post>>,
    #[has_one(Post, foreign_key = "user_id")]
    first_post: Loaded<Option<Post>>,
    #[many_to_many(Role, junction = "user_roles")]
    roles: Loaded<Vec<Role>>,
    #[many_through(Comment, through = Post)]
    comments: Loaded<Vec<Comment>>,
    #[column(relation)]
    post_count: Loaded<i64>,
    #[column(relation)]
    role_count: Loaded<i64>,
}

impl User {
    fn post_count() -> nakara_database::HasManyCount<User, Post> {
        User::posts().count_into(|user, count| user.post_count = count.into())
    }

    fn role_count() -> nakara_database::ManyToManyCount<User> {
        User::roles().count_into(|user, count| user.role_count = count.into())
    }
}

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "posts", inputs = "prefixed")]
struct Post {
    id: i64,
    user_id: i64,
    title: String,
    #[has_many(Comment)]
    comments: Loaded<Vec<Comment>>,
}

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "comments", inputs = "prefixed")]
struct Comment {
    id: i64,
    post_id: i64,
    body: String,
}

/// The same `posts` table with its author, to exercise `BelongsTo`.
#[derive(Debug, PartialEq, Model)]
#[model(table = "posts", inputs = "prefixed")]
struct Authored {
    id: i64,
    user_id: i64,
    title: String,
    #[belongs_to(User, foreign_key = "user_id")]
    author: Loaded<Option<User>>,
}

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "roles", inputs = "prefixed")]
struct Role {
    id: i64,
    name: String,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "typed_values", inputs = "prefixed")]
struct TypedValue {
    id: i64,
    token: uuid::Uuid,
    data: serde_json::Value,
    happened_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "ulid_records", inputs = "prefixed")]
struct UlidRecord {
    id: ulid::Ulid,
    name: String,
    #[column(auto_create)]
    created_at: i64,
    #[column(auto_update)]
    updated_at: i64,
    #[column(soft_delete)]
    deleted_at: Option<i64>,
}

#[derive(Debug, PartialEq, Model)]
#[model(
    table = "generated_uuid_records",
    primary_key_type = "uuid",
    inputs = "prefixed"
)]
struct GeneratedUuidRecord {
    id: uuid::Uuid,
    name: String,
}

#[derive(Debug, PartialEq, Model)]
#[model(
    table = "generated_ulid_records",
    primary_key_type = "ulid",
    inputs = "prefixed"
)]
struct GeneratedUlidRecord {
    id: ulid::Ulid,
    name: String,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "articles", inputs = "prefixed")]
struct Article {
    id: i64,
    title: String,
    #[column(auto_create)]
    created_at: i64,
    #[column(auto_update)]
    updated_at: i64,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "notes", inputs = "prefixed")]
struct Note {
    id: i64,
    body: String,
    #[column(auto_update)]
    updated_at: i64,
    #[column(original)]
    original: Original,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "docs", inputs = "prefixed")]
struct Doc {
    id: i64,
    title: String,
    #[column(soft_delete)]
    deleted_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "soft_relation_parents", inputs = "prefixed")]
struct SoftRelationParent {
    id: i64,
    #[has_many(SoftRelationPost, foreign_key = "parent_id")]
    posts: Loaded<Vec<SoftRelationPost>>,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "soft_relation_posts", inputs = "prefixed")]
struct SoftRelationPost {
    id: i64,
    parent_id: i64,
    title: String,
    #[column(soft_delete)]
    deleted_at: Option<i64>,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "tags", inputs = "prefixed")]
struct Tag {
    #[column(primary, name = "tag_id")]
    key: i64,
    label: Option<String>,
}

async fn database() -> Database {
    let pool = connect_pool(
        &ConnectionConfig::new(DatabaseDriver::Sqlite)
            .url("sqlite::memory:")
            .max_connections(1),
    )
    .await
    .unwrap();
    let database = Database::new(pool);
    database
        .execute_trusted("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, status TEXT NOT NULL, created_at INTEGER NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO users (id, name, status, created_at) VALUES (1, 'Ada', 'active', 2), (2, 'Lin', 'inactive', 1), (3, 'Mia', 'active', 3)")
        .await
        .unwrap();
    database
}

#[tokio::test]
async fn model_supports_ulid_keys_and_epoch_timestamps() {
    let database = database().await;
    database
        .execute_trusted(
            "CREATE TABLE ulid_records (id TEXT PRIMARY KEY, name TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, deleted_at INTEGER)",
        )
        .await
        .unwrap();

    let id = ulid::Ulid::new();
    let record = UlidRecord {
        id,
        name: "first".into(),
        created_at: 0,
        updated_at: 0,
        deleted_at: None,
    }
    .create_on(&database)
    .await
    .unwrap();

    assert_eq!(record.id, id);
    assert!(record.created_at > 0);
    assert!(record.updated_at > 0);
    assert_eq!(record.deleted_at, None);

    let mut record = record;
    record.delete_on(&database).await.unwrap();
    assert!(record.deleted_at.is_some());
}

#[tokio::test]
async fn model_generates_declared_uuid_and_ulid_primary_keys() {
    let database = database().await;
    database
        .execute_trusted(
            "CREATE TABLE generated_uuid_records (id TEXT PRIMARY KEY, name TEXT NOT NULL)",
        )
        .await
        .unwrap();
    database
        .execute_trusted(
            "CREATE TABLE generated_ulid_records (id TEXT PRIMARY KEY, name TEXT NOT NULL)",
        )
        .await
        .unwrap();

    let uuid = GeneratedUuidRecord {
        id: uuid::Uuid::nil(),
        name: "uuid".into(),
    }
    .create_on(&database)
    .await
    .unwrap();
    assert!(!uuid.id.is_nil());

    let ulid = GeneratedUlidRecord {
        id: ulid::Ulid::nil(),
        name: "ulid".into(),
    }
    .create_on(&database)
    .await
    .unwrap();
    assert_ne!(ulid.id, ulid::Ulid::nil());
}

#[tokio::test]
async fn builder_compiles_binds_and_executes_selects() {
    let database = database().await;
    let query = database
        .table("users")
        .unwrap()
        .select(["id", "name"])
        .unwrap()
        .where_equal("status", "active")
        .unwrap()
        .order_by("created_at", Order::Desc)
        .unwrap();
    let sql = query.to_sql();
    assert!(sql.contains("SELECT"));
    assert!(sql.contains("WHERE"));
    assert_eq!(query.bind_count(), 1);

    let rows = query.get().await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].try_get::<i64, _>("id").unwrap(), 3);
    assert_eq!(rows[0].try_get::<String, _>("name").unwrap(), "Mia");
    assert_eq!(
        database
            .table("users")
            .unwrap()
            .where_equal("status", "active")
            .unwrap()
            .count()
            .await
            .unwrap(),
        2
    );

    assert!(
        !database
            .table("users")
            .unwrap()
            .where_equal("status", "missing")
            .unwrap()
            .exists()
            .await
            .unwrap()
    );

    database
        .execute_trusted("CREATE TABLE flags (id INTEGER PRIMARY KEY, enabled INTEGER NOT NULL, weight REAL NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO flags (id, enabled, weight) VALUES (1, 1, 1.5), (2, 0, 2.5)")
        .await
        .unwrap();
    assert_eq!(
        database
            .table("flags")
            .unwrap()
            .where_eq("enabled", true)
            .unwrap()
            .where_eq("weight", 1.5_f64)
            .unwrap()
            .count()
            .await
            .unwrap(),
        1
    );
    let flag = database
        .table("flags")
        .unwrap()
        .where_eq("id", 1_i64)
        .unwrap()
        .first()
        .await
        .unwrap()
        .unwrap();
    assert!(flag.try_get_bool("enabled").unwrap());
}

#[tokio::test]
async fn model_query_bulk_mutations_reuse_filters_without_hooks() {
    let database = database().await;

    let updated = User::query_on(database.clone())
        .unwrap()
        .where_equal("status", "inactive")
        .unwrap()
        .bulk_update()
        .unwrap()
        .set("status", "archived")
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 1);

    let deleted = User::query_on(database.clone())
        .unwrap()
        .where_equal("status", "archived")
        .unwrap()
        .bulk_delete()
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(deleted.rows_affected(), 1);
    assert_eq!(User::query_on(database).unwrap().count().await.unwrap(), 2);
}

#[tokio::test]
async fn http_allowlists_reject_unknown_filter_and_sort_fields() {
    let database = database().await;
    let users = User::query_on(database)
        .unwrap()
        .where_allowed_equal("status", "active", &[UserColumn::Status])
        .unwrap()
        .order_by_allowed(Some("-created_at"), &[UserColumn::CreatedAt])
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(users[0].id, 3);

    let result = User::find()
        .unwrap()
        .order_by_allowed(Some("name; DROP TABLE users"), &[UserColumn::Name]);
    assert!(matches!(
        result,
        Err(nakara_database::DatabaseError::Configuration(_))
    ));
}

#[tokio::test]
async fn query_observer_counts_repeated_query_shapes() {
    let database = database().await;
    let observer = nakara_database::QueryObserver::warn_after(2);
    observer
        .scope(async {
            for _ in 0..2 {
                User::query_on(database.clone())
                    .unwrap()
                    .where_equal("status", "active")
                    .unwrap()
                    .get()
                    .await
                    .unwrap();
            }
        })
        .await;
    assert_eq!(observer.query_count(), 2);
    assert_eq!(observer.repeated_count(), 1);
}

#[tokio::test]
async fn mutation_builders_bind_values_and_return_rows() {
    let database = database().await;

    let inserted = database
        .insert_into("users")
        .unwrap()
        .value("id", 4_i64)
        .unwrap()
        .value("name", "Nia")
        .unwrap()
        .value("status", "active")
        .unwrap()
        .value("created_at", 4_i64)
        .unwrap()
        .returning(["id", "name"])
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(inserted.len(), 1);
    assert_eq!(inserted[0].try_get::<i64, _>("id").unwrap(), 4);
    assert_eq!(inserted[0].try_get::<String, _>("name").unwrap(), "Nia");

    let updated = database
        .update("users")
        .unwrap()
        .set("status", "inactive")
        .unwrap()
        .where_eq("id", 4_i64)
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 1);

    let deleted = database
        .delete_from("users")
        .unwrap()
        .where_eq("id", 4_i64)
        .unwrap()
        .returning(["id"])
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(deleted[0].try_get::<i64, _>("id").unwrap(), 4);

    database
        .execute_trusted("CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NULL)")
        .await
        .unwrap();
    database
        .insert_into("notes")
        .unwrap()
        .value("id", 1_i64)
        .unwrap()
        .value("body", Option::<String>::None)
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(
        database
            .table("notes")
            .unwrap()
            .where_eq("body", Option::<String>::None)
            .unwrap()
            .count()
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn raw_execution_keeps_values_parameterized() {
    let database = database().await;
    let affected = database
        .execute(
            "UPDATE users SET status = ? WHERE name = ?",
            ["inactive".into(), "Ada".into()],
        )
        .await
        .unwrap();
    assert_eq!(affected.rows_affected(), 1);
    assert_eq!(
        database
            .table("users")
            .unwrap()
            .where_eq("name", "Ada")
            .unwrap()
            .where_eq("status", "inactive")
            .unwrap()
            .count()
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn model_derive_conditions_pagination_and_batched_relations_work() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted(
            "INSERT INTO posts (id, user_id, title) VALUES (1, 1, 'A'), (2, 1, 'B'), (3, 2, 'C')",
        )
        .await
        .unwrap();

    assert_eq!(
        User::query_on(&database)
            .unwrap()
            .find(1_i64)
            .await
            .unwrap()
            .unwrap()
            .name,
        "Ada"
    );
    assert!(
        User::query_on(&database)
            .unwrap()
            .find_or_fail(99_i64)
            .await
            .is_err()
    );
    let active_or_early = User::query_on(&database)
        .unwrap()
        .where_eq("status", "active")
        .unwrap()
        .or_where_eq("created_at", 1_i64)
        .unwrap()
        .where_between("id", 1_i64, 3_i64)
        .unwrap()
        .where_in("id", [1_i64, 2_i64, 3_i64])
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(active_or_early.len(), 3);

    let page = User::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .paginate_page(PageRequest::new(2, 2).unwrap())
        .await
        .unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.total_pages(), 2);
    assert_eq!(page.items[0].id, 3);

    database
        .execute_trusted("CREATE TABLE roles (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted(
            "CREATE TABLE user_roles (user_id INTEGER NOT NULL, role_id INTEGER NOT NULL)",
        )
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO roles (id, name) VALUES (1, 'admin'), (2, 'writer')")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO user_roles (user_id, role_id) VALUES (1, 1), (1, 2), (2, 2)")
        .await
        .unwrap();

    // Not loaded until asked for.
    let plain = User::query_on(&database).unwrap().get().await.unwrap();
    assert!(!plain[0].posts.is_loaded());

    // One preload per relation, each a single batched query.
    let users = User::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .preload(User::posts())
        .preload(User::first_post())
        .preload(User::roles())
        .get()
        .await
        .unwrap();
    assert_eq!(users[0].posts.get().unwrap().len(), 2);
    assert_eq!(users[1].posts.get().unwrap()[0].title, "C");
    // Loaded but empty differs from not loaded.
    assert_eq!(users[2].posts.get().map(Vec::len), Some(0));
    assert_eq!(
        users[0].first_post.get().unwrap().as_ref().unwrap().title,
        "A"
    );
    assert!(users[2].first_post.get().unwrap().is_none());
    assert_eq!(users[0].roles.get().unwrap().len(), 2);
    assert_eq!(users[1].roles.get().unwrap()[0].name, "writer");
    assert!(users[2].roles.get().unwrap().is_empty());

    // Counts without loading rows, like Lucid's withCount.
    let counted = User::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .preload(User::post_count())
        .preload(User::role_count())
        .get()
        .await
        .unwrap();
    let posts: Vec<_> = counted
        .iter()
        .map(|user| *user.post_count.get().unwrap())
        .collect();
    let roles: Vec<_> = counted
        .iter()
        .map(|user| *user.role_count.get().unwrap())
        .collect();
    assert_eq!(posts, [2, 1, 0]);
    assert_eq!(roles, [2, 1, 0]);

    // Constraints narrow the relation query, like Lucid's preload callback.
    let narrowed = User::query_on(&database)
        .unwrap()
        .where_eq("id", 1_i64)
        .unwrap()
        .preload(User::posts().constrain(|query| query.where_eq("title", "B")))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(narrowed.posts.get().unwrap().len(), 1);
    assert_eq!(narrowed.posts.get().unwrap()[0].title, "B");

    // Several parents share one owner; each receives it.
    let posts = Authored::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .preload(Authored::author())
        .get()
        .await
        .unwrap();
    assert_eq!(posts.len(), 3);
    assert_eq!(posts[0].author.get().unwrap().as_ref().unwrap().name, "Ada");
    assert_eq!(posts[1].author.get().unwrap().as_ref().unwrap().name, "Ada");
    assert_eq!(posts[2].author.get().unwrap().as_ref().unwrap().name, "Lin");

    assert_eq!(
        database
            .delete_from(User::TABLE)
            .unwrap()
            .where_eq(User::PRIMARY_KEY, 3_i64)
            .unwrap()
            .execute()
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    assert!(
        User::query_on(&database)
            .unwrap()
            .find(3_i64)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn transaction_insert_rolls_back_when_dropped() {
    let database = database().await;
    {
        let mut transaction = database.begin().await.unwrap();
        transaction
            .insert_into("users")
            .unwrap()
            .value("id", 4_i64)
            .unwrap()
            .value("name", "Nia")
            .unwrap()
            .value("status", "active")
            .unwrap()
            .value("created_at", 4_i64)
            .unwrap()
            .execute()
            .await
            .unwrap();
    }
    assert!(
        User::query_on(&database)
            .unwrap()
            .find(4_i64)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn transaction_insert_returning_hydrates_inserted_rows() {
    let database = database().await;
    let mut transaction = database.begin().await.unwrap();
    let rows = transaction
        .insert_into("users")
        .unwrap()
        .value("id", 4_i64)
        .unwrap()
        .value("name", "Nia")
        .unwrap()
        .value("status", "active")
        .unwrap()
        .value("created_at", 4_i64)
        .unwrap()
        .returning(["id", "name"])
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].try_get::<i64, _>("id").unwrap(), 4);
    assert_eq!(rows[0].try_get::<String, _>("name").unwrap(), "Nia");
    transaction.commit().await.unwrap();
}

#[tokio::test]
async fn transaction_fluent_mutation_builders_commit_and_guard_predicates() {
    let database = database().await;
    let mut transaction = database.begin().await.unwrap();
    assert!(
        transaction
            .update("users")
            .unwrap()
            .set("status", "inactive")
            .unwrap()
            .execute()
            .await
            .is_err()
    );
    assert!(
        transaction
            .delete_from("users")
            .unwrap()
            .execute()
            .await
            .is_err()
    );
    assert_eq!(
        transaction
            .update("users")
            .unwrap()
            .set("status", "inactive")
            .unwrap()
            .where_eq("id", 1_i64)
            .unwrap()
            .execute()
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    assert_eq!(
        transaction
            .delete_from("users")
            .unwrap()
            .where_eq("id", 2_i64)
            .unwrap()
            .execute()
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    transaction.commit().await.unwrap();
    assert_eq!(
        User::query_on(&database)
            .unwrap()
            .find(1_i64)
            .await
            .unwrap()
            .unwrap()
            .status,
        "inactive"
    );
    assert!(
        User::query_on(&database)
            .unwrap()
            .find(2_i64)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn transaction_value_helpers_remain_available_for_dynamic_fields() {
    let database = database().await;
    let mut transaction = database.begin().await.unwrap();
    transaction
        .insert_values(
            "users",
            [
                ("id".into(), 4_i64.into()),
                ("name".into(), "Nia".into()),
                ("status".into(), "active".into()),
                ("created_at".into(), 4_i64.into()),
            ],
        )
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert!(
        User::query_on(&database)
            .unwrap()
            .find(4_i64)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn joins_grouping_and_having_execute_with_validated_identifiers() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE profiles (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, label TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO profiles (id, user_id, label) VALUES (1, 1, 'admin'), (2, 1, 'editor'), (3, 2, 'reader')")
        .await
        .unwrap();
    let joined = database
        .table("users")
        .unwrap()
        .select_as("name", "user_name")
        .unwrap()
        .select_join_as("profiles", "label", "profile_label")
        .unwrap()
        .inner_join("profiles", "id", "user_id")
        .unwrap()
        .order_by_asc("id")
        .unwrap();
    let sql = joined.to_sql();
    assert!(sql.contains("JOIN"));
    let rows = joined.get().await.unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].try_get::<String, _>("user_name").unwrap(), "Ada");

    let grouped = database
        .table("profiles")
        .unwrap()
        .select(["user_id"])
        .unwrap()
        .group_by(["user_id"])
        .unwrap()
        .having_compare("user_id", nakara_database::Comparison::GreaterThan, 1_i64)
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].try_get::<i64, _>("user_id").unwrap(), 2);
}

#[tokio::test]
async fn common_predicates_aggregates_distinct_and_outer_joins_execute() {
    let database = database().await;
    let grouped = database
        .table("users")
        .unwrap()
        .where_group(|group| {
            group
                .where_eq("status", "active")?
                .or_where_eq("created_at", 1_i64)
        })
        .unwrap()
        .where_not_in("id", [3_i64])
        .unwrap()
        .where_not_between("created_at", 9_i64, 10_i64)
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(grouped.len(), 2);

    let aggregate = database
        .table("users")
        .unwrap()
        .count_as("id", "total")
        .unwrap()
        .sum_as("created_at", "created_sum")
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(aggregate[0].try_get::<i64, _>("total").unwrap(), 3);
    assert_eq!(aggregate[0].try_get::<i64, _>("created_sum").unwrap(), 6);

    let distinct = database
        .table("users")
        .unwrap()
        .select(["status"])
        .unwrap()
        .distinct()
        .get()
        .await
        .unwrap();
    assert_eq!(distinct.len(), 2);

    database
        .execute_trusted(
            "CREATE TABLE empty_profiles (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL)",
        )
        .await
        .unwrap();
    let left = database
        .table("users")
        .unwrap()
        .left_join("empty_profiles", "id", "user_id")
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(left.len(), 3);
}

#[tokio::test]
async fn mutation_predicates_and_atomic_arithmetic_execute() {
    let database = database().await;
    let updated = database
        .update("users")
        .unwrap()
        .increment("created_at", 10_i64)
        .unwrap()
        .where_in("id", [1_i64, 2_i64])
        .unwrap()
        .where_compare("created_at", nakara_database::Comparison::LessThan, 3_i64)
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 2);
    assert_eq!(
        User::query_on(&database)
            .unwrap()
            .find(1_i64)
            .await
            .unwrap()
            .unwrap()
            .created_at,
        12
    );

    let deleted = database
        .delete_from("users")
        .unwrap()
        .where_between("id", 2_i64, 3_i64)
        .unwrap()
        .where_not_in("id", [3_i64])
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(deleted.rows_affected(), 1);
    assert!(
        User::query_on(&database)
            .unwrap()
            .find(2_i64)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn typed_values_round_trip_through_model_derive() {
    let database = database().await;
    database
        .execute_trusted(
            "CREATE TABLE typed_values (id INTEGER PRIMARY KEY, token TEXT NOT NULL, data TEXT NOT NULL, happened_at TEXT NOT NULL)",
        )
        .await
        .unwrap();
    let token = uuid::Uuid::new_v4();
    let data = serde_json::json!({"role": "admin", "active": true});
    let happened_at = chrono::DateTime::parse_from_rfc3339("2026-12-01T11:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    database
        .insert_into("typed_values")
        .unwrap()
        .value("id", 1_i64)
        .unwrap()
        .value("token", token)
        .unwrap()
        .value("data", data.clone())
        .unwrap()
        .value("happened_at", happened_at)
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(
        TypedValue::query_on(&database)
            .unwrap()
            .find(1_i64)
            .await
            .unwrap()
            .unwrap(),
        TypedValue {
            id: 1,
            token,
            data,
            happened_at,
        }
    );
}

#[tokio::test]
async fn one_condition_api_serves_select_update_delete_and_transactions() {
    let database = database().await;

    // Grouped OR conditions were select-only before; they now work on every
    // builder because `Conditions` is defined once.
    let mut transaction = database.begin().await.unwrap();
    let updated = transaction
        .update("users")
        .unwrap()
        .increment("created_at", 100_i64)
        .unwrap()
        .where_group(|group| group.where_eq("id", 1_i64)?.or_where_eq("id", 2_i64))
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 2);
    let deleted = transaction
        .delete_from("users")
        .unwrap()
        .where_gt("id", 2_i64)
        .unwrap()
        .returning(["id"])
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(deleted.len(), 1);
    transaction.commit().await.unwrap();

    assert_eq!(
        User::query_on(&database)
            .unwrap()
            .find(1_i64)
            .await
            .unwrap()
            .unwrap()
            .created_at,
        102
    );
    assert!(
        User::query_on(&database)
            .unwrap()
            .find(3_i64)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn model_query_chains_builder_methods_and_hydrates_models() {
    let database = database().await;
    let query = User::query_on(&database)
        .unwrap()
        .where_in("id", [1_i64, 2_i64, 3_i64])
        .unwrap()
        .order_by_desc("id")
        .unwrap()
        .limit(2);
    assert_eq!(query.bind_count(), 3);
    let users = query.clone().get().await.unwrap();
    assert_eq!(users.iter().map(|user| user.id).collect::<Vec<_>>(), [3, 2]);
    assert_eq!(query.first_or_fail().await.unwrap().id, 3);
    assert!(
        User::query_on(&database)
            .unwrap()
            .where_eq("id", 99_i64)
            .unwrap()
            .first_or_fail()
            .await
            .is_err()
    );
}

#[tokio::test]
async fn selects_and_model_queries_run_inside_a_transaction() {
    let database = database().await;
    let mut transaction = database.begin().await.unwrap();
    transaction
        .insert_into("users")
        .unwrap()
        .value("id", 4_i64)
        .unwrap()
        .value("name", "Nia")
        .unwrap()
        .value("status", "active")
        .unwrap()
        .value("created_at", 4_i64)
        .unwrap()
        .execute()
        .await
        .unwrap();

    // The uncommitted row is visible only through the transaction.
    assert_eq!(
        transaction
            .table("users")
            .unwrap()
            .where_eq("id", 4_i64)
            .unwrap()
            .count()
            .await
            .unwrap(),
        1
    );
    let page = nakara_database::ModelQuery::<User, _>::on(&mut transaction)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .paginate_page(PageRequest::new(2, 2).unwrap())
        .await
        .unwrap();
    assert_eq!(page.total, 4);
    assert_eq!(
        page.items.iter().map(|user| user.id).collect::<Vec<_>>(),
        [3, 4]
    );

    drop(transaction);
    assert!(
        User::query_on(&database)
            .unwrap()
            .find(4_i64)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn default_connection_powers_db_facade_models_and_managed_transactions() {
    // The only test that touches the process-wide default connection.
    let database = database().await;
    database.set_default();

    assert_eq!(User::query().unwrap().get().await.unwrap().len(), 3);
    assert_eq!(
        User::query()
            .unwrap()
            .find(1_i64)
            .await
            .unwrap()
            .unwrap()
            .name,
        "Ada"
    );
    assert_eq!(
        nakara_database::Db::table("users")
            .unwrap()
            .where_eq("status", "active")
            .unwrap()
            .count()
            .await
            .unwrap(),
        2
    );

    // Commit on Ok: every query takes the transaction with `.using(trx)`.
    nakara_database::Db::transaction(|trx| {
        Box::pin(async move {
            nakara_database::Db::update("users")?
                .set("status", "archived")?
                .where_eq("id", 1_i64)?
                .using(trx)
                .execute()
                .await?;
            let inside = User::query()?.using(trx).find(1_i64).await?;
            assert_eq!(inside.unwrap().status, "archived");
            Ok::<_, nakara_database::DatabaseError>(())
        })
    })
    .await
    .unwrap();
    assert_eq!(
        User::query()
            .unwrap()
            .find(1_i64)
            .await
            .unwrap()
            .unwrap()
            .status,
        "archived"
    );

    // Roll back on Err.
    let failed = nakara_database::Db::transaction(|trx| {
        Box::pin(async move {
            nakara_database::Db::delete_from("users")?
                .where_eq("id", 2_i64)?
                .using(trx)
                .execute()
                .await?;
            Err::<(), _>(nakara_database::DatabaseError::Configuration(
                "abort".into(),
            ))
        })
    })
    .await;
    assert!(failed.is_err());
    assert!(User::query().unwrap().find(2_i64).await.unwrap().is_some());

    // The managed-transaction future is Send, so it can run in a spawned task.
    tokio::spawn(async {
        nakara_database::Db::transaction(|trx| {
            Box::pin(async move {
                User::query()?
                    .using(trx)
                    .where_eq("id", 1_i64)?
                    .exists()
                    .await
            })
        })
        .await
        .unwrap()
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn preload_runs_on_the_transactions_executor() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL)")
        .await
        .unwrap();
    let mut transaction = database.begin().await.unwrap();
    transaction
        .insert_into("posts")
        .unwrap()
        .value("id", 100_i64)
        .unwrap()
        .value("user_id", 1_i64)
        .unwrap()
        .value("title", "Uncommitted")
        .unwrap()
        .execute()
        .await
        .unwrap();
    let user = User::query_on(&mut transaction)
        .unwrap()
        .where_eq("id", 1_i64)
        .unwrap()
        .preload(User::posts())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert!(user.posts.get().unwrap().iter().any(|post| post.id == 100));
}

#[tokio::test]
async fn scoped_connections_isolate_concurrent_tasks() {
    let first = database().await;
    let second = database().await;
    second
        .delete_from("users")
        .unwrap()
        .where_gt("id", 1_i64)
        .unwrap()
        .execute()
        .await
        .unwrap();

    // Each scope resolves the default connection to its own database, with
    // no process-wide default involved.
    let (all, one) = tokio::join!(
        first.scope(async {
            nakara_database::Db::table("users")
                .unwrap()
                .count()
                .await
                .unwrap()
        }),
        second.scope(async {
            nakara_database::Db::table("users")
                .unwrap()
                .count()
                .await
                .unwrap()
        }),
    );
    assert_eq!((all, one), (3, 1));
}

#[tokio::test]
async fn save_creates_updates_and_deletes_with_auto_timestamps() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE articles (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL)")
        .await
        .unwrap();

    // Unsaved (id 0): save inserts and fills in the generated key.
    let mut article = Article {
        id: 0,
        title: "Draft".into(),
        created_at: 0,
        updated_at: 0,
    };
    article.save_on(&database).await.unwrap();
    assert_eq!(article.id, 1);
    assert!(article.created_at > 0);
    let created_at = article.created_at;

    // Saved: save updates; only `auto_update` moves.
    article.title = "Final".into();
    article.updated_at = 0;
    article.save_on(&database).await.unwrap();
    let stored = Article::query_on(&database)
        .unwrap()
        .find(1_i64)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.title, "Final");
    assert_eq!(stored.created_at, created_at);
    assert!(stored.updated_at > 0);

    // `create` returns the persisted model; a second one gets the next key.
    let mut second = Article {
        id: 0,
        title: "Second".into(),
        created_at: 0,
        updated_at: 0,
    }
    .create_on(&database)
    .await
    .unwrap();
    assert_eq!(second.id, 2);

    assert_eq!(second.delete_on(&database).await.unwrap(), 1);
    assert_eq!(
        Article::query_on(&database).unwrap().count().await.unwrap(),
        1
    );
    // An unsaved model cannot be deleted.
    let mut unsaved = Article {
        id: 0,
        title: "x".into(),
        created_at: 0,
        updated_at: 0,
    };
    assert!(unsaved.delete_on(&database).await.is_err());
}

#[tokio::test]
async fn primary_field_and_column_attributes_map_names_and_optional_values() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE tags (tag_id INTEGER PRIMARY KEY, label TEXT NULL)")
        .await
        .unwrap();
    assert_eq!(Tag::PRIMARY_KEY, "tag_id");
    let mut tag = Tag {
        key: 0,
        label: None,
    };
    tag.save_on(&database).await.unwrap();
    assert_eq!(tag.key, 1);
    tag.label = Some("rust".into());
    tag.save_on(&database).await.unwrap();
    let stored = Tag::query_on(&database)
        .unwrap()
        .find(1_i64)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.label.as_deref(), Some("rust"));
}

#[tokio::test]
async fn save_runs_inside_a_transaction_and_rolls_back() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE tags (tag_id INTEGER PRIMARY KEY, label TEXT NULL)")
        .await
        .unwrap();
    {
        let mut transaction = database.begin().await.unwrap();
        let mut tag = Tag {
            key: 0,
            label: Some("temp".into()),
        };
        tag.save_on(&mut transaction).await.unwrap();
        assert_eq!(tag.key, 1);
    }
    assert_eq!(Tag::query_on(&database).unwrap().count().await.unwrap(), 0);
}

#[tokio::test]
async fn count_matches_the_rows_a_query_returns() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted(
            "INSERT INTO posts (id, user_id, title) VALUES (1, 1, 'A'), (2, 1, 'B'), (3, 2, 'C')",
        )
        .await
        .unwrap();

    // A left join repeats users once per post: 2 + 1 + 1 (user 3 has none).
    let joined = database
        .table("users")
        .unwrap()
        .left_join("posts", "id", "user_id")
        .unwrap();
    assert_eq!(joined.clone().count().await.unwrap(), 4);
    assert_eq!(joined.get().await.unwrap().len(), 4);

    // GROUP BY counts groups, not underlying rows.
    let grouped = database
        .table("posts")
        .unwrap()
        .select(["user_id"])
        .unwrap()
        .group_by(["user_id"])
        .unwrap();
    assert_eq!(grouped.clone().count().await.unwrap(), 2);
    assert_eq!(grouped.get().await.unwrap().len(), 2);

    // DISTINCT counts distinct values.
    let distinct = database
        .table("posts")
        .unwrap()
        .select(["user_id"])
        .unwrap()
        .distinct();
    assert_eq!(distinct.clone().count().await.unwrap(), 2);
    assert_eq!(distinct.get().await.unwrap().len(), 2);

    // Ordering and paging never change the total.
    let page = database
        .table("posts")
        .unwrap()
        .select(["user_id"])
        .unwrap()
        .distinct()
        .order_by_asc("user_id")
        .unwrap()
        .limit(1);
    assert_eq!(page.count().await.unwrap(), 2);
}

#[tokio::test]
async fn original_snapshot_limits_save_to_changed_columns() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL, updated_at INTEGER NOT NULL)")
        .await
        .unwrap();
    // A sentinel timestamp shows whether `save` ran an UPDATE.
    database
        .execute_trusted("INSERT INTO notes (id, body, updated_at) VALUES (1, 'a', 5)")
        .await
        .unwrap();

    let mut note = Note::query_on(&database)
        .unwrap()
        .find(1_i64)
        .await
        .unwrap()
        .unwrap();
    assert!(!note.is_dirty());

    // Nothing changed: no query, and `auto_update` does not move.
    note.save_on(&database).await.unwrap();
    assert_eq!(note.updated_at, 5);

    note.body = "b".into();
    assert_eq!(note.dirty_columns(), ["body"]);
    note.save_on(&database).await.unwrap();
    assert!(note.updated_at > 5);
    assert!(!note.is_dirty());
    let stored = Note::query_on(&database)
        .unwrap()
        .find(1_i64)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (stored.body.as_str(), stored.updated_at),
        ("b", note.updated_at)
    );

    // A new model is entirely dirty until saved; insert takes a snapshot.
    let mut fresh = Note {
        id: 0,
        body: "c".into(),
        updated_at: 0,
        original: Original::default(),
    };
    assert!(fresh.is_dirty());
    fresh.save_on(&database).await.unwrap();
    assert_eq!(fresh.id, 2);
    assert!(!fresh.is_dirty());
}

#[tokio::test]
async fn scoped_uses_the_database_bound_in_a_container() {
    let first = database().await;
    let second = database().await;
    second
        .delete_from("users")
        .unwrap()
        .where_gt("id", 1_i64)
        .unwrap()
        .execute()
        .await
        .unwrap();
    let mut with_first = nakara_core::Container::new();
    with_first.bind(first);
    let mut with_second = nakara_core::Container::new();
    with_second.bind(second);

    let count = || async {
        nakara_database::Db::table("users")
            .unwrap()
            .count()
            .await
            .unwrap()
    };
    let (a, b) = tokio::join!(
        nakara_database::scoped(&with_first, count()),
        nakara_database::scoped(&with_second, count()),
    );
    assert_eq!((a, b), (3, 1));
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "members", hooks, inputs = "prefixed")]
struct Member {
    id: i64,
    email: String,
    score: i64,
    #[column(relation)]
    events: Loaded<Vec<&'static str>>,
}

impl Member {
    fn with_email(email: &str) -> Self {
        Self {
            id: 0,
            email: email.into(),
            score: 0,
            events: Loaded::default(),
        }
    }

    fn record(&mut self, event: &'static str) {
        match self.events.get_mut() {
            Some(events) => events.push(event),
            None => self.events = vec![event].into(),
        }
    }
}

impl ModelHooks for Member {
    async fn before_save(&mut self) -> DatabaseResult<()> {
        self.email = self.email.trim().to_lowercase();
        self.record("before_save");
        Ok(())
    }

    async fn before_create(&mut self) -> DatabaseResult<()> {
        self.record("before_create");
        Ok(())
    }

    async fn after_create(&mut self) -> DatabaseResult<()> {
        self.record("after_create");
        Ok(())
    }

    async fn before_update(&mut self) -> DatabaseResult<()> {
        self.record("before_update");
        Ok(())
    }

    async fn after_save(&mut self) -> DatabaseResult<()> {
        self.record("after_save");
        Ok(())
    }

    async fn before_delete(&mut self) -> DatabaseResult<()> {
        if self.score < 0 {
            return Err(nakara_database::DatabaseError::Configuration(
                "blocked".into(),
            ));
        }
        self.record("before_delete");
        Ok(())
    }
}

async fn members() -> Database {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE members (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL, score INTEGER NOT NULL)")
        .await
        .unwrap();
    database
}

#[tokio::test]
async fn lifecycle_hooks_run_in_lucid_order_and_can_abort() {
    let database = members().await;
    let mut member = Member::with_email("  Ada@Example.COM ");
    member.save_on(&database).await.unwrap();
    // before_save can rewrite a column before it is written.
    let stored = Member::query_on(&database)
        .unwrap()
        .find(member.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.email, "ada@example.com");
    assert_eq!(
        member.events.get().unwrap(),
        &["before_save", "before_create", "after_create", "after_save"]
    );

    member.events = Loaded::default();
    member.score = 5;
    member.save_on(&database).await.unwrap();
    assert_eq!(
        member.events.get().unwrap(),
        &["before_save", "before_update", "after_save"]
    );

    // A Before* hook that fails stops the delete.
    member.score = -1;
    assert!(member.delete_on(&database).await.is_err());
    assert_eq!(
        Member::query_on(&database).unwrap().count().await.unwrap(),
        1
    );
    member.score = 0;
    assert_eq!(member.delete_on(&database).await.unwrap(), 1);
}

#[tokio::test]
async fn merge_assigns_columns_by_name_and_type_checks_values() {
    let database = members().await;
    let mut member = Member::with_email("a@example.com");
    member
        .merge([("email", QueryValue::from("b@example.com"))])
        .unwrap()
        .merge([("score", QueryValue::from(7_i64))])
        .unwrap();
    assert_eq!((member.email.as_str(), member.score), ("b@example.com", 7));
    assert!(member.merge([("nope", QueryValue::from(1_i64))]).is_err());
    assert!(
        member
            .merge([("score", QueryValue::from("seven"))])
            .is_err()
    );
    member.save_on(&database).await.unwrap();
    assert_eq!(member.id, 1);
}

#[tokio::test]
async fn first_or_create_update_or_create_and_create_many() {
    let database = members().await;

    let made = Member::query_on(&database)
        .unwrap()
        .where_eq("email", "x@example.com")
        .unwrap()
        .first_or_create(|| Member::with_email("x@example.com"))
        .await
        .unwrap();
    let again = Member::query_on(&database)
        .unwrap()
        .where_eq("email", "x@example.com")
        .unwrap()
        .first_or_create(|| unreachable!("the row exists"))
        .await
        .unwrap();
    assert_eq!(made.id, again.id);

    let updated = Member::query_on(&database)
        .unwrap()
        .where_eq("email", "x@example.com")
        .unwrap()
        .update_or_create(|| unreachable!("the row exists"), |member| member.score = 9)
        .await
        .unwrap();
    assert_eq!(updated.id, made.id);
    let stored = Member::query_on(&database)
        .unwrap()
        .find(made.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.score, 9);
    let inserted = Member::query_on(&database)
        .unwrap()
        .where_eq("email", "new@example.com")
        .unwrap()
        .update_or_create(
            || Member::with_email("new@example.com"),
            |member| member.score = 1,
        )
        .await
        .unwrap();
    assert_ne!(inserted.id, made.id);

    let many = Member::create_many_on(
        &database,
        vec![
            Member::with_email("m1@example.com"),
            Member::with_email("m2@example.com"),
        ],
    )
    .await
    .unwrap();
    assert!(many[0].id > 0 && many[1].id > many[0].id);
    assert_eq!(
        Member::query_on(&database).unwrap().count().await.unwrap(),
        4
    );
}

impl User {
    /// A reusable scope is a function returning a condition.
    fn active() -> Cond {
        UserColumn::Status.eq("active")
    }
}

#[tokio::test]
async fn typed_columns_filter_and_terminals_take_the_connection() {
    let database = database().await;

    // SeaORM-style: `find()` has no connection until `all(&db)`.
    let active = User::find()
        .unwrap()
        .filter(User::active())
        .unwrap()
        .order_by_desc(UserColumn::Id)
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        active.iter().map(|user| user.id).collect::<Vec<_>>(),
        [3, 1]
    );

    // Grouped conditions: (status = inactive OR id = 3) AND created_at >= 1.
    let grouped = User::find()
        .unwrap()
        .filter(
            Cond::any()
                .add(UserColumn::Status.equal("inactive"))
                .add(UserColumn::Id.equal(3_i64)),
        )
        .unwrap()
        .filter(UserColumn::CreatedAt.greater_than_or_equal(1_i64))
        .unwrap()
        .order_by_asc(UserColumn::Id)
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        grouped.iter().map(|user| user.id).collect::<Vec<_>>(),
        [2, 3]
    );

    // `and` / `or` combinators, `is_in`, `between`.
    let combined = UserColumn::Id.is_in([1_i64, 2_i64]).and(
        UserColumn::Name
            .starts_with("A")
            .or(UserColumn::Name.ends_with("n")),
    );
    let rows = User::find()
        .unwrap()
        .filter(combined)
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(rows.iter().map(|user| user.id).collect::<Vec<_>>(), [1, 2]);
    let between = User::find()
        .unwrap()
        .filter(UserColumn::Id.between(2_i64, 3_i64))
        .unwrap()
        .count(&database)
        .await
        .unwrap();
    assert_eq!(between, 2);

    // `contains` matches `%` and `_` literally.
    database
        .execute_trusted("INSERT INTO users (id, name, status, created_at) VALUES (4, '50% off', 'active', 4), (5, 'a_b', 'active', 5)")
        .await
        .unwrap();
    let literal = |text: &str| {
        User::find()
            .unwrap()
            .filter(UserColumn::Name.contains(text))
            .unwrap()
    };
    assert_eq!(literal("%").count(&database).await.unwrap(), 1);
    assert_eq!(literal("_").count(&database).await.unwrap(), 1);
    assert_eq!(literal("a").count(&database).await.unwrap(), 3);

    // `find_by_id`, `one`, `exists`.
    assert_eq!(
        User::find_by_id(1_i64)
            .unwrap()
            .one(&database)
            .await
            .unwrap()
            .unwrap()
            .name,
        "Ada"
    );
    assert!(
        User::find_by_id(99_i64)
            .unwrap()
            .one(&database)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        User::find_by_id(99_i64)
            .unwrap()
            .one_or_fail(&database)
            .await
            .is_err()
    );
    assert!(User::find().unwrap().exists(&database).await.unwrap());

    // Paginator: pages numbered from 0.
    let mut pages = User::find()
        .unwrap()
        .order_by_asc(UserColumn::Id)
        .unwrap()
        .paginate(&database, 2);
    assert_eq!(pages.num_items().await.unwrap(), 5);
    assert_eq!(pages.num_pages().await.unwrap(), 3);
    assert_eq!(pages.fetch_page(2).await.unwrap().len(), 1);
    let mut seen = 0;
    while let Some(page) = pages.fetch_and_next().await.unwrap() {
        seen += page.len();
    }
    assert_eq!(seen, 5);

    // Statements without a connection: `exec(&db)`.
    let updated = User::update_many()
        .unwrap()
        .set("status", "archived")
        .unwrap()
        .filter(UserColumn::Id.is_in([4_i64, 5_i64]))
        .unwrap()
        .exec(&database)
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 2);
    assert_eq!(
        User::delete_by_id(4_i64)
            .unwrap()
            .exec(&database)
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    let deleted = User::delete_many()
        .unwrap()
        .filter(UserColumn::Status.eq("archived"))
        .unwrap()
        .exec(&database)
        .await
        .unwrap();
    assert_eq!(deleted.rows_affected(), 1);

    // An empty `is_in` is an error, not a silent match-nothing.
    assert!(
        User::find()
            .unwrap()
            .filter(UserColumn::Id.is_in(Vec::<i64>::new()))
            .is_err()
    );
}

#[tokio::test]
async fn soft_delete_hides_rows_until_restored_or_forced() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE docs (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, deleted_at TEXT NULL)")
        .await
        .unwrap();
    let mut keep = Doc {
        id: 0,
        title: "keep".into(),
        deleted_at: None,
    };
    keep.save_on(&database).await.unwrap();
    let mut gone = Doc {
        id: 0,
        title: "gone".into(),
        deleted_at: None,
    };
    gone.save_on(&database).await.unwrap();

    // `delete` keeps the row and stamps it.
    assert_eq!(gone.delete_on(&database).await.unwrap(), 1);
    assert!(gone.deleted_at.is_some());
    assert_eq!(Doc::find().unwrap().count(&database).await.unwrap(), 1);
    assert_eq!(
        Doc::find()
            .unwrap()
            .with_trashed()
            .count(&database)
            .await
            .unwrap(),
        2
    );
    let trashed = Doc::find()
        .unwrap()
        .only_trashed()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(trashed.len(), 1);
    assert_eq!(trashed[0].title, "gone");
    assert!(
        Doc::find_by_id(gone.id)
            .unwrap()
            .one(&database)
            .await
            .unwrap()
            .is_none()
    );

    gone.restore_on(&database).await.unwrap();
    assert_eq!(Doc::find().unwrap().count(&database).await.unwrap(), 2);

    // `force_delete` removes the row for good.
    assert_eq!(gone.force_delete_on(&database).await.unwrap(), 1);
    assert_eq!(
        Doc::find()
            .unwrap()
            .with_trashed()
            .count(&database)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn relation_preload_respects_soft_delete_scope() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE soft_relation_parents (id INTEGER PRIMARY KEY)")
        .await
        .unwrap();
    database
        .execute_trusted("CREATE TABLE soft_relation_posts (id INTEGER PRIMARY KEY, parent_id INTEGER NOT NULL, title TEXT NOT NULL, deleted_at INTEGER NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO soft_relation_parents (id) VALUES (1)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO soft_relation_posts (id, parent_id, title, deleted_at) VALUES (1, 1, 'live', NULL), (2, 1, 'deleted', 1)")
        .await
        .unwrap();

    let load = |relation| async {
        SoftRelationParent::find()
            .unwrap()
            .preload(relation)
            .one(&database)
            .await
            .unwrap()
            .unwrap()
    };

    let live = load(SoftRelationParent::posts()).await;
    assert_eq!(live.posts.get().unwrap().len(), 1);
    assert_eq!(live.posts.get().unwrap()[0].title, "live");

    let all = load(SoftRelationParent::posts().with_trashed()).await;
    assert_eq!(all.posts.get().unwrap().len(), 2);

    let deleted = load(SoftRelationParent::posts().only_trashed()).await;
    assert_eq!(deleted.posts.get().unwrap().len(), 1);
    assert_eq!(deleted.posts.get().unwrap()[0].title, "deleted");
}

#[tokio::test]
async fn through_nested_preload_and_load_on_existing_models() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("CREATE TABLE comments (id INTEGER PRIMARY KEY, post_id INTEGER NOT NULL, body TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted(
            "INSERT INTO posts (id, user_id, title) VALUES (1, 1, 'A'), (2, 1, 'B'), (3, 2, 'C')",
        )
        .await
        .unwrap();
    database
        .execute_trusted(
            "INSERT INTO comments (id, post_id, body) VALUES (1, 1, 'x'), (2, 1, 'y'), (3, 3, 'z')",
        )
        .await
        .unwrap();

    // HasManyThrough: user -> posts -> comments.
    let users = User::find()
        .unwrap()
        .order_by_asc(UserColumn::Id)
        .unwrap()
        .preload(User::comments())
        .all(&database)
        .await
        .unwrap();
    let bodies = |user: &User| -> Vec<String> {
        user.comments
            .get()
            .unwrap()
            .iter()
            .map(|c| c.body.clone())
            .collect()
    };
    assert_eq!(bodies(&users[0]), ["x", "y"]);
    assert_eq!(bodies(&users[1]), ["z"]);
    assert!(bodies(&users[2]).is_empty());

    // Nested preload: a constraint can preload on the related model.
    let nested = User::find_by_id(1_i64)
        .unwrap()
        .preload(
            User::posts()
                .constrain(|posts| Ok(posts.order_by_asc("id")?.preload(Post::comments()))),
        )
        .one(&database)
        .await
        .unwrap()
        .unwrap();
    let posts = nested.posts.get().unwrap();
    assert_eq!(posts[0].comments.get().unwrap().len(), 2);
    assert_eq!(posts[1].comments.get().unwrap().len(), 0);

    // `load` fills a relation on models fetched earlier.
    let mut loaded = User::find().unwrap().all(&database).await.unwrap();
    assert!(!loaded[0].posts.is_loaded());
    User::posts().load(&mut loaded, &database).await.unwrap();
    assert_eq!(loaded[0].posts.get().unwrap().len(), 2);
}

#[tokio::test]
async fn insert_many_writes_one_statement_and_splits_huge_batches() {
    let database = members().await;
    let batch = |from: i64, to: i64| {
        (from..to)
            .map(|index| Member {
                id: 0,
                email: format!("m{index}@example.com"),
                score: index,
                events: Loaded::default(),
            })
            .collect::<Vec<_>>()
    };

    let result = Member::insert_many(batch(0, 3))
        .unwrap()
        .exec(&database)
        .await
        .unwrap();
    assert_eq!(result.rows_affected(), 3);
    assert_eq!(Member::find().unwrap().count(&database).await.unwrap(), 3);

    // More rows than one statement can bind (30,000 / 2 columns): split.
    let result = Member::insert_many(batch(3, 15_100))
        .unwrap()
        .exec(&database)
        .await
        .unwrap();
    assert_eq!(result.rows_affected(), 15_097);
    assert_eq!(
        Member::find().unwrap().count(&database).await.unwrap(),
        15_100
    );
    let last = Member::find()
        .unwrap()
        .filter(MemberColumn::Score.eq(15_099_i64))
        .unwrap()
        .one(&database)
        .await
        .unwrap();
    assert_eq!(last.unwrap().email, "m15099@example.com");

    // Mixed keyed and unkeyed models are rejected, and so is an empty batch.
    let mut mixed = batch(0, 2);
    mixed[1].id = 99;
    assert!(Member::insert_many(mixed).is_err());
    assert!(Member::insert_many(Vec::new()).is_err());
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "settings", inputs = "prefixed")]
struct Setting {
    #[column(primary, name = "k")]
    key: String,
    #[column(name = "v")]
    value: i64,
}

#[tokio::test]
async fn on_conflict_updates_or_skips_existing_keys() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE settings (k TEXT PRIMARY KEY, v INTEGER NOT NULL)")
        .await
        .unwrap();
    let setting = |key: &str, value: i64| Setting {
        key: key.into(),
        value,
    };
    Setting::insert_many([setting("a", 1), setting("b", 2)])
        .unwrap()
        .exec(&database)
        .await
        .unwrap();

    // Upsert: `a` is overwritten, `c` is new.
    Setting::insert_many([setting("a", 10), setting("c", 3)])
        .unwrap()
        .on_conflict(
            OnConflict::columns(["k"])
                .unwrap()
                .update_columns(["v"])
                .unwrap(),
        )
        .exec(&database)
        .await
        .unwrap();
    let value = |key: &'static str| {
        let database = database.clone();
        async move {
            Setting::find_by_id(key)
                .unwrap()
                .one(&database)
                .await
                .unwrap()
                .map(|setting| setting.value)
        }
    };
    assert_eq!(
        (value("a").await, value("b").await, value("c").await),
        (Some(10), Some(2), Some(3))
    );

    // Skip: the existing row stays, the new one is inserted.
    Setting::insert_many([setting("a", 99), setting("d", 4)])
        .unwrap()
        .on_conflict(OnConflict::columns(["k"]).unwrap())
        .exec(&database)
        .await
        .unwrap();
    assert_eq!((value("a").await, value("d").await), (Some(10), Some(4)));

    // Without `on_conflict` a duplicate key is an error.
    assert!(
        Setting::insert_many([setting("a", 0)])
            .unwrap()
            .exec(&database)
            .await
            .is_err()
    );
    assert!(OnConflict::columns(Vec::<&str>::new()).is_err());
}

#[derive(Debug, PartialEq, FromQueryResult)]
struct StatusCount {
    status: String,
    total: i64,
}

#[derive(Debug, PartialEq, FromQueryResult)]
struct PostWithAuthor {
    title: String,
    #[column(name = "author_name")]
    author: String,
    note: Option<chrono::DateTime<chrono::Utc>>,
}

#[tokio::test]
async fn query_results_fill_plain_structs_for_aggregates_and_joins() {
    let database = database().await;

    // Aggregate with GROUP BY, starting from a model query.
    let counts = User::find()
        .unwrap()
        .select(["status"])
        .unwrap()
        .count_as("id", "total")
        .unwrap()
        .group_by(["status"])
        .unwrap()
        .order_by_asc("status")
        .unwrap()
        .into_model::<StatusCount>()
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        counts,
        [
            StatusCount {
                status: "active".into(),
                total: 2
            },
            StatusCount {
                status: "inactive".into(),
                total: 1
            },
        ]
    );

    // A join projecting columns of both tables under safe aliases. The
    // soft-delete filter and the typed conditions still apply.
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL, note TEXT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO posts (id, user_id, title, note) VALUES (1, 1, 'A', NULL), (2, 2, 'B', '2026-01-02T03:04:05+00:00')")
        .await
        .unwrap();
    let posts = QueryBuilder::from_table("posts")
        .unwrap()
        .inner_join("users", "user_id", "id")
        .unwrap()
        .select(["title"])
        .unwrap()
        .add_select(["note"])
        .unwrap()
        .select_join_as("users", "name", "author_name")
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .into_model::<PostWithAuthor>()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(posts.len(), 2);
    assert_eq!(
        (posts[0].title.as_str(), posts[0].author.as_str()),
        ("A", "Ada")
    );
    assert_eq!(posts[0].note, None);
    assert!(posts[1].note.is_some());
    assert_eq!(
        QueryBuilder::from_table("posts")
            .unwrap()
            .select(["title", "note"])
            .unwrap()
            .select_join_as("users", "name", "author_name")
            .unwrap()
            .inner_join("users", "user_id", "id")
            .unwrap()
            .where_eq("id", 2_i64)
            .unwrap()
            .into_model::<PostWithAuthor>()
            .all(&database)
            .await
            .unwrap()[0]
            .author,
        "Lin"
    );
}

#[tokio::test]
async fn subqueries_exists_and_cursors_page_without_offsets() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted(
            "INSERT INTO posts (id, user_id, title) VALUES (1, 1, 'A'), (2, 1, 'B'), (3, 2, 'C')",
        )
        .await
        .unwrap();
    let ids = |users: Vec<User>| users.into_iter().map(|user| user.id).collect::<Vec<_>>();

    // IN (SELECT ...) through a typed column, from a model query.
    let authors = Post::find()
        .unwrap()
        .select(["user_id"])
        .unwrap()
        .subquery()
        .unwrap();
    let with_posts = User::find()
        .unwrap()
        .filter(UserColumn::Id.in_subquery(authors.clone()))
        .unwrap()
        .order_by_asc(UserColumn::Id)
        .unwrap();
    assert_eq!(ids(with_posts.all(&database).await.unwrap()), [1, 2]);
    let without_posts = User::find()
        .unwrap()
        .filter(UserColumn::Id.not_in_subquery(authors))
        .unwrap();
    assert_eq!(ids(without_posts.all(&database).await.unwrap()), [3]);

    // Correlated EXISTS. Bound values keep their order across the outer query
    // and the subquery: 'inactive', then 'C', then 'Lin'.
    let has_post_c = QueryBuilder::from_table("posts")
        .unwrap()
        .where_column("user_id", Comparison::Eq, "users", "id")
        .unwrap()
        .where_eq("title", "C")
        .unwrap()
        .subquery();
    let found = User::find()
        .unwrap()
        .where_eq("status", "inactive")
        .unwrap()
        .where_exists(has_post_c.clone())
        .unwrap()
        .where_eq("name", "Lin")
        .unwrap();
    assert_eq!(ids(found.all(&database).await.unwrap()), [2]);
    let none = User::find().unwrap().where_not_exists(has_post_c).unwrap();
    assert_eq!(ids(none.all(&database).await.unwrap()), [1, 3]);

    // Cursor: keyset paging on the primary key.
    let rows = |cursor: nakara_database::Cursor<User, ()>| async {
        ids(cursor.all(&database).await.unwrap())
    };
    let users = || User::find().unwrap();
    assert_eq!(rows(users().cursor_by("id").first(2)).await, [1, 2]);
    assert_eq!(
        rows(users().cursor_by("id").after(2_i64).first(2)).await,
        [3]
    );
    assert_eq!(rows(users().cursor_by("id").last(2)).await, [2, 3]);
    assert_eq!(
        rows(users().cursor_by("id").before(3_i64).last(1)).await,
        [2]
    );
    assert_eq!(
        rows(
            users()
                .order_by_desc("id")
                .unwrap()
                .cursor_by("id")
                .after(1_i64)
        )
        .await,
        [2, 3],
        "the cursor replaces any other ordering"
    );
}

#[tokio::test]
async fn composite_cursors_joined_models_and_locks() {
    let database = database().await;

    // Cursor over (score, id): scores repeat, so `id` breaks the ties.
    database
        .execute_trusted("CREATE TABLE members (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL, score INTEGER NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO members (email, score) VALUES ('a', 1), ('b', 1), ('c', 2), ('d', 2), ('e', 3)")
        .await
        .unwrap();
    let page = |cursor: nakara_database::Cursor<Member, ()>| async {
        cursor
            .all(&database)
            .await
            .unwrap()
            .into_iter()
            .map(|member| member.email)
            .collect::<Vec<_>>()
    };
    let members = || Member::find().unwrap().cursor_by_columns(["score", "id"]);
    assert_eq!(page(members().first(2)).await, ["a", "b"]);
    assert_eq!(
        page(members().after_values([1_i64, 2_i64]).first(2)).await,
        ["c", "d"]
    );
    assert_eq!(
        page(members().after_values([2_i64, 3_i64]).first(5)).await,
        ["d", "e"]
    );
    assert_eq!(
        page(members().before_values([2_i64, 4_i64]).last(2)).await,
        ["b", "c"]
    );
    assert!(
        Member::find()
            .unwrap()
            .cursor_by_columns(["score", "id"])
            .after(1_i64)
            .all(&database)
            .await
            .is_err()
    );

    // A left join returns the model and the related model from one query.
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted(
            "INSERT INTO posts (id, user_id, title) VALUES (1, 1, 'A'), (2, 1, 'B'), (3, 2, 'C')",
        )
        .await
        .unwrap();
    let pairs = User::find()
        .unwrap()
        .also_related::<Post>("id", "user_id")
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    let shown = pairs
        .iter()
        .map(|(user, post)| (user.id, post.as_ref().map(|post| post.title.as_str())))
        .collect::<Vec<_>>();
    assert_eq!(
        shown,
        [(1, Some("A")), (1, Some("B")), (2, Some("C")), (3, None)]
    );
    // Both models read their own `id` despite the shared column name.
    assert_eq!(pairs[2].1.as_ref().unwrap().id, 3);
    let filtered = User::find()
        .unwrap()
        .filter(UserColumn::Status.eq("inactive"))
        .unwrap()
        .also_related::<Post>("id", "user_id")
        .unwrap()
        .one(&database)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(filtered.0.name, "Lin");

    // SQLite has no row locks: the lock request is left out of the SQL.
    let locked = User::query_on(&database)
        .unwrap()
        .where_eq("id", 1_i64)
        .unwrap()
        .lock_for_update()
        .skip_locked();
    assert!(!locked.to_sql().contains("FOR UPDATE"));
    assert!(locked.first().await.unwrap().is_some());
}

#[derive(Debug, PartialEq, FromQueryResult)]
struct LowerName {
    id: i64,
    lower_name: String,
}

#[derive(Debug, PartialEq, FromQueryResult)]
struct Newest {
    user_id: i64,
    newest: i64,
}

#[tokio::test]
async fn raw_fragments_and_derived_tables_keep_bindings_in_order() {
    let database = database().await;

    // `where_raw` binds its values; the SQL itself is a literal.
    let found = User::find()
        .unwrap()
        .where_eq("status", "active")
        .unwrap()
        .where_raw("LOWER(name) = ?", ["ada"])
        .unwrap()
        .where_gt("created_at", 0_i64)
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Ada");
    assert!(
        User::find()
            .unwrap()
            .where_raw("LOWER(name) = ?", ["a", "b"])
            .is_err()
    );
    assert!(
        User::find()
            .unwrap()
            .where_raw("name = ?", [Option::<String>::None])
            .is_err()
    );

    // `select_raw` and `order_by_raw` into a plain struct.
    let names = User::find()
        .unwrap()
        .select(["id"])
        .unwrap()
        .select_raw("LOWER(name)", "lower_name")
        .unwrap()
        .order_by_raw("LOWER(name)", Order::Desc)
        .into_model::<LowerName>()
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        names
            .iter()
            .map(|row| row.lower_name.as_str())
            .collect::<Vec<_>>(),
        ["mia", "lin", "ada"]
    );

    // A derived table: the newest post per user, then filter that result.
    // Bound values travel in order: the inner 'Z', then the outer 1.
    database
        .execute_trusted("CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL)")
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO posts (id, user_id, title) VALUES (1, 1, 'A'), (2, 1, 'B'), (3, 2, 'C'), (4, 2, 'Z')")
        .await
        .unwrap();
    let latest = QueryBuilder::from_table("posts")
        .unwrap()
        .select(["user_id"])
        .unwrap()
        .max_as("id", "newest")
        .unwrap()
        .where_ne("title", "Z")
        .unwrap()
        .group_by(["user_id"])
        .unwrap()
        .subquery();
    let rows = QueryBuilder::from_subquery(latest, "latest")
        .unwrap()
        .where_gt("newest", 1_i64)
        .unwrap()
        .order_by_asc("user_id")
        .unwrap()
        .into_model::<Newest>()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        rows,
        [
            Newest {
                user_id: 1,
                newest: 2
            },
            Newest {
                user_id: 2,
                newest: 3
            }
        ]
    );
}

#[tokio::test]
async fn scalar_aggregates_return_floats_and_none_without_rows() {
    let database = database().await;
    let users = || database.table("users").unwrap();
    assert_eq!(users().sum("created_at").await.unwrap(), Some(6.0));
    assert_eq!(users().average("created_at").await.unwrap(), Some(2.0));
    assert_eq!(users().min("created_at").await.unwrap(), Some(1.0));
    assert_eq!(users().max("created_at").await.unwrap(), Some(3.0));
    assert_eq!(
        users()
            .where_eq("status", "active")
            .unwrap()
            .sum("created_at")
            .await
            .unwrap(),
        Some(5.0)
    );
    assert_eq!(
        users()
            .where_eq("status", "nobody")
            .unwrap()
            .max("created_at")
            .await
            .unwrap(),
        None
    );
    assert!(users().sum("id; DROP TABLE users").await.is_err());
}

#[tokio::test]
async fn model_aggregates_skip_soft_deleted_rows() {
    let database = database().await;
    database
        .execute_trusted("CREATE TABLE docs (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, deleted_at TEXT NULL)")
        .await
        .unwrap();
    for title in ["a", "b"] {
        let mut doc = Doc {
            id: 0,
            title: title.into(),
            deleted_at: None,
        };
        doc.save_on(&database).await.unwrap();
    }
    let mut gone = Doc::find_by_id(2)
        .unwrap()
        .one(&database)
        .await
        .unwrap()
        .unwrap();
    gone.delete_on(&database).await.unwrap();
    let docs = || Doc::query_on(&database).unwrap();
    assert_eq!(docs().sum("id").await.unwrap(), Some(1.0));
    assert_eq!(docs().with_trashed().sum("id").await.unwrap(), Some(3.0));
    assert_eq!(docs().only_trashed().max("id").await.unwrap(), Some(2.0));
}
