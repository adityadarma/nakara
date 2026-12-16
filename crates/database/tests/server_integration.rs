//! One ORM scenario run against every supported server.
//!
//! SQLite always runs. PostgreSQL and MySQL/MariaDB run when
//! `NAKARA_TEST_POSTGRES_URL` / `NAKARA_TEST_MYSQL_URL` point at a disposable
//! server, as in CI. The scenario creates `it_*` tables and drops them again.

extern crate nakara_database as nakara;

use nakara_database::{
    BelongsTo, ColumnTrait, Comparison, Conditions, ConnectionConfig, Database, DatabaseDriver,
    FromQueryResult, HasMany, Loaded, ManyToMany, Model, PageRequest, QueryChain, connect_pool,
};

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "it_authors", inputs = "prefixed")]
struct Author {
    id: i64,
    name: String,
    #[column(relation)]
    books: Loaded<Vec<Book>>,
    #[column(relation)]
    book_count: Loaded<i64>,
}

impl Author {
    fn book_count() -> nakara_database::HasManyCount<Author, Book> {
        Author::books().count_into(|author, count| author.book_count = count.into())
    }

    fn books() -> HasMany<Author, Book> {
        HasMany::new(
            "author_id",
            |author: &Author| author.id,
            |book: &Book| book.author_id,
            |author, books| author.books = books.into(),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "it_books", inputs = "prefixed")]
struct Book {
    id: i64,
    author_id: i64,
    title: String,
    subtitle: Option<String>,
    #[column(auto_create)]
    created_at: i64,
    #[column(auto_update)]
    updated_at: i64,
    #[column(relation)]
    author: Loaded<Option<Box<Author>>>,
    #[column(relation)]
    tags: Loaded<Vec<Tag>>,
    #[column(relation)]
    tag_count: Loaded<i64>,
}

impl Book {
    fn tag_count() -> nakara_database::ManyToManyCount<Book> {
        Book::tags().count_into(|book, count| book.tag_count = count.into())
    }

    fn author() -> BelongsTo<Book, Author> {
        BelongsTo::new(
            "id",
            |book: &Book| book.author_id,
            |author: &Author| author.id,
            |book, author| book.author = author.map(Box::new).into(),
        )
    }

    fn tags() -> ManyToMany<Book, Tag> {
        ManyToMany::new(
            "it_book_tags",
            "book_id",
            "tag_id",
            |book: &Book| book.id,
            |tag: &Tag| tag.id,
            |book, tags| book.tags = tags.into(),
        )
    }
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "it_docs", inputs = "prefixed")]
struct Doc {
    id: i64,
    title: String,
    #[column(soft_delete)]
    deleted_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, PartialEq, FromQueryResult)]
struct Newest {
    author_id: i64,
    newest: i64,
}

#[derive(Debug, PartialEq, FromQueryResult)]
struct AuthorBooks {
    author_id: i64,
    total: i64,
}

#[derive(Debug, PartialEq, Model)]
#[model(table = "it_settings", inputs = "prefixed")]
struct Setting {
    #[column(primary, name = "k")]
    key: String,
    #[column(name = "v")]
    value: i64,
}

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "it_tags", inputs = "prefixed")]
struct Tag {
    id: i64,
    label: String,
}

async fn open(driver: DatabaseDriver, url: &str) -> Database {
    let config = ConnectionConfig::new(driver)
        .url(url.to_owned())
        .max_connections(if url.starts_with("sqlite") { 1 } else { 4 });
    Database::new(connect_pool(&config).await.unwrap())
}

fn ddl(driver: DatabaseDriver) -> (&'static str, &'static str) {
    // (auto-increment primary key, integer column)
    match driver {
        DatabaseDriver::Postgres => ("BIGSERIAL PRIMARY KEY", "BIGINT"),
        DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
            ("BIGINT AUTO_INCREMENT PRIMARY KEY", "BIGINT")
        }
        DatabaseDriver::Sqlite => ("INTEGER PRIMARY KEY AUTOINCREMENT", "INTEGER"),
    }
}

async fn drop_tables(database: &Database) {
    for table in [
        "it_book_tags",
        "it_books",
        "it_tags",
        "it_authors",
        "it_docs",
        "it_settings",
    ] {
        database
            .execute_trusted(&format!("DROP TABLE IF EXISTS {table}"))
            .await
            .unwrap();
    }
}

async fn scenario(database: Database) {
    let driver = database.driver();
    let (key, int) = ddl(driver);
    drop_tables(&database).await;
    for sql in [
        format!("CREATE TABLE it_authors (id {key}, name VARCHAR(100) NOT NULL)"),
        format!("CREATE TABLE it_tags (id {key}, label VARCHAR(100) NOT NULL)"),
        format!(
            "CREATE TABLE it_books (id {key}, author_id {int} NOT NULL, title VARCHAR(100) NOT NULL, subtitle VARCHAR(100) NULL, created_at {int} NOT NULL, updated_at {int} NOT NULL)"
        ),
        format!(
            "CREATE TABLE it_docs (id {key}, title VARCHAR(100) NOT NULL, deleted_at VARCHAR(64) NULL)"
        ),
        "CREATE TABLE it_settings (k VARCHAR(50) PRIMARY KEY, v BIGINT NOT NULL)".to_owned(),
        format!("CREATE TABLE it_book_tags (book_id {int} NOT NULL, tag_id {int} NOT NULL)"),
    ] {
        database.execute_trusted(&sql).await.unwrap();
    }

    // Insert: generated keys come back via RETURNING or last_insert_id.
    let mut ada = Author {
        id: 0,
        name: "Ada".into(),
        books: Loaded::default(),
        book_count: Loaded::default(),
    };
    ada.save_on(&database).await.unwrap();
    assert!(ada.id > 0, "{driver:?}: insert must fill the generated key");
    let lin = Author {
        id: 0,
        name: "Lin".into(),
        books: Loaded::default(),
        book_count: Loaded::default(),
    }
    .create_on(&database)
    .await
    .unwrap();
    assert_ne!(ada.id, lin.id);

    let new_book = |author_id: i64, title: &str| Book {
        id: 0,
        author_id,
        title: title.into(),
        subtitle: None,
        created_at: 0,
        updated_at: 0,
        author: Loaded::default(),
        tags: Loaded::default(),
        tag_count: Loaded::default(),
    };
    let mut first = new_book(ada.id, "First")
        .create_on(&database)
        .await
        .unwrap();
    let mut second = new_book(ada.id, "Second")
        .create_on(&database)
        .await
        .unwrap();
    let third = new_book(lin.id, "Third")
        .create_on(&database)
        .await
        .unwrap();
    assert!(first.created_at > 0 && first.updated_at > 0, "{driver:?}");

    // Update through save.
    first.title = "First, revised".into();
    first.save_on(&database).await.unwrap();
    let stored = Book::query_on(&database)
        .unwrap()
        .find(first.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.title, "First, revised");
    assert_eq!(stored.created_at, first.created_at);

    // NULL round-trips through insert and update without shifting binds.
    first.subtitle = Some("a subtitle".into());
    first.save_on(&database).await.unwrap();
    first.subtitle = None;
    first.save_on(&database).await.unwrap();
    let stored = Book::query_on(&database)
        .unwrap()
        .find(first.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.subtitle, None, "{driver:?}");
    assert_eq!(stored.title, "First, revised");

    // Typed columns, LIKE with literal wildcards, and `Cond` groups.
    for name in ["50% off", "a_b"] {
        Author {
            id: 0,
            name: name.into(),
            books: Loaded::default(),
            book_count: Loaded::default(),
        }
        .create_on(&database)
        .await
        .unwrap();
    }
    let named = |text: &'static str| {
        Author::find()
            .unwrap()
            .filter(AuthorColumn::Name.contains(text))
            .unwrap()
    };
    assert_eq!(named("%").count(&database).await.unwrap(), 1, "{driver:?}");
    assert_eq!(named("_").count(&database).await.unwrap(), 1, "{driver:?}");
    let either = Author::find()
        .unwrap()
        .filter(
            nakara_database::Cond::any()
                .add(AuthorColumn::Name.eq("Ada"))
                .add(AuthorColumn::Name.starts_with("L")),
        )
        .unwrap()
        .order_by_asc(AuthorColumn::Id)
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(either.len(), 2, "{driver:?}");
    Author::delete_many()
        .unwrap()
        .filter(AuthorColumn::Id.gt(lin.id))
        .unwrap()
        .exec(&database)
        .await
        .unwrap();

    // Soft delete keeps the row hidden until restored.
    let mut doc = Doc {
        id: 0,
        title: "doc".into(),
        deleted_at: None,
    };
    doc.save_on(&database).await.unwrap();
    doc.delete_on(&database).await.unwrap();
    assert_eq!(Doc::find().unwrap().count(&database).await.unwrap(), 0);
    assert_eq!(
        Doc::find()
            .unwrap()
            .only_trashed()
            .count(&database)
            .await
            .unwrap(),
        1,
        "{driver:?}"
    );
    doc.restore_on(&database).await.unwrap();
    assert_eq!(
        Doc::find().unwrap().count(&database).await.unwrap(),
        1,
        "{driver:?}"
    );

    // One multi-row INSERT.
    let bulk = Tag::insert_many((0..250).map(|index| Tag {
        id: 0,
        label: format!("bulk{index}"),
    }))
    .unwrap()
    .exec(&database)
    .await
    .unwrap();
    assert_eq!(bulk.rows_affected(), 250, "{driver:?}");
    assert_eq!(Tag::find().unwrap().count(&database).await.unwrap(), 250);
    Tag::delete_many().unwrap().exec(&database).await.unwrap();

    // Upsert and skip-on-conflict.
    let setting = |key: &str, value: i64| Setting {
        key: key.into(),
        value,
    };
    Setting::insert_many([setting("a", 1)])
        .unwrap()
        .exec(&database)
        .await
        .unwrap();
    Setting::insert_many([setting("a", 5), setting("b", 6)])
        .unwrap()
        .on_conflict(
            nakara_database::OnConflict::columns(["k"])
                .unwrap()
                .update_columns(["v"])
                .unwrap(),
        )
        .exec(&database)
        .await
        .unwrap();
    Setting::insert_many([setting("a", 9), setting("c", 7)])
        .unwrap()
        .on_conflict(nakara_database::OnConflict::columns(["k"]).unwrap())
        .exec(&database)
        .await
        .unwrap();
    let stored = Setting::find()
        .unwrap()
        .order_by_asc("k")
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        stored
            .iter()
            .map(|s| (s.key.as_str(), s.value))
            .collect::<Vec<_>>(),
        [("a", 5), ("b", 6), ("c", 7)],
        "{driver:?}"
    );

    // Many-to-many junction rows and tags.
    let rust = Tag {
        id: 0,
        label: "rust".into(),
    }
    .create_on(&database)
    .await
    .unwrap();
    let sql = Tag {
        id: 0,
        label: "sql".into(),
    }
    .create_on(&database)
    .await
    .unwrap();
    for (book, tag) in [(first.id, rust.id), (first.id, sql.id), (second.id, sql.id)] {
        database
            .insert_into("it_book_tags")
            .unwrap()
            .value("book_id", book)
            .unwrap()
            .value("tag_id", tag)
            .unwrap()
            .execute()
            .await
            .unwrap();
    }

    // Preload every relation kind.
    let authors = Author::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .preload(Author::books().constrain(|books| books.order_by_asc("id")))
        .get()
        .await
        .unwrap();
    assert_eq!(authors[0].books.get().unwrap().len(), 2, "{driver:?}");
    assert_eq!(authors[1].books.get().unwrap()[0].id, third.id);

    let books = Book::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .preload(Book::author())
        .preload(Book::tags())
        .get()
        .await
        .unwrap();
    assert_eq!(books.len(), 3);
    assert_eq!(books[0].author.get().unwrap().as_ref().unwrap().name, "Ada");
    assert_eq!(books[2].author.get().unwrap().as_ref().unwrap().name, "Lin");
    assert_eq!(books[0].tags.get().unwrap().len(), 2, "{driver:?}");
    assert!(books[2].tags.get().unwrap().is_empty());

    // Counts per parent without loading rows.
    let counted = Author::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .preload(Author::book_count())
        .get()
        .await
        .unwrap();
    assert_eq!(
        counted
            .iter()
            .map(|a| *a.book_count.get().unwrap())
            .collect::<Vec<_>>(),
        [2, 1],
        "{driver:?}"
    );
    let tagged = Book::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .preload(Book::tag_count())
        .get()
        .await
        .unwrap();
    assert_eq!(
        tagged
            .iter()
            .map(|b| *b.tag_count.get().unwrap())
            .collect::<Vec<_>>(),
        [2, 1, 0],
        "{driver:?}"
    );

    // Grouped aggregate into a plain struct.
    let totals = Book::find()
        .unwrap()
        .select(["author_id"])
        .unwrap()
        .count_as("id", "total")
        .unwrap()
        .group_by(["author_id"])
        .unwrap()
        .order_by_asc("author_id")
        .unwrap()
        .into_model::<AuthorBooks>()
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        totals,
        [
            AuthorBooks {
                author_id: ada.id,
                total: 2
            },
            AuthorBooks {
                author_id: lin.id,
                total: 1
            },
        ],
        "{driver:?}"
    );

    // Subquery, correlated EXISTS, and a keyset cursor.
    let writers = Book::find()
        .unwrap()
        .select(["author_id"])
        .unwrap()
        .subquery()
        .unwrap();
    let with_books = Author::find()
        .unwrap()
        .filter(AuthorColumn::Id.in_subquery(writers))
        .unwrap()
        .count(&database)
        .await
        .unwrap();
    assert_eq!(with_books, 2, "{driver:?}");
    let third_title = nakara_database::QueryBuilder::from_table("it_books")
        .unwrap()
        .where_column("author_id", Comparison::Eq, "it_authors", "id")
        .unwrap()
        .where_eq("title", "Third")
        .unwrap()
        .subquery();
    let owner = Author::find()
        .unwrap()
        .where_not_null("name")
        .unwrap()
        .where_exists(third_title)
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(owner.len(), 1, "{driver:?}");
    assert_eq!(owner[0].id, lin.id);
    let page = Book::find()
        .unwrap()
        .cursor_by("id")
        .after(first.id)
        .first(5)
        .all(&database)
        .await
        .unwrap();
    assert_eq!(page.len(), 2, "{driver:?}");
    let tail = Book::find()
        .unwrap()
        .cursor_by("id")
        .last(1)
        .all(&database)
        .await
        .unwrap();
    assert_eq!(tail[0].id, third.id, "{driver:?}");

    // Joined models and composite cursors, on every driver.
    let joined = Book::find()
        .unwrap()
        .also_related::<Author>("author_id", "id")
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(joined.len(), 3, "{driver:?}");
    assert_eq!(joined[0].1.as_ref().unwrap().name, "Ada");
    assert_eq!(joined[2].1.as_ref().unwrap().name, "Lin");
    let ordered = Book::find()
        .unwrap()
        .cursor_by_columns(["author_id", "id"])
        .after_values([ada.id, first.id])
        .first(5)
        .all(&database)
        .await
        .unwrap();
    assert_eq!(
        ordered.iter().map(|book| book.id).collect::<Vec<_>>(),
        [second.id, third.id],
        "{driver:?}"
    );

    // Row locks (PostgreSQL, MySQL, MariaDB). SQLite has none.
    if driver != DatabaseDriver::Sqlite {
        let mut holder = database.begin().await.unwrap();
        let held = Book::query_on(&mut holder)
            .unwrap()
            .where_eq("id", first.id)
            .unwrap()
            .lock_for_update()
            .first()
            .await
            .unwrap();
        assert!(held.is_some(), "{driver:?}");
        {
            let mut other = database.begin().await.unwrap();
            let skipped = Book::query_on(&mut other)
                .unwrap()
                .where_eq("id", first.id)
                .unwrap()
                .lock_for_update()
                .skip_locked()
                .first()
                .await
                .unwrap();
            assert!(skipped.is_none(), "{driver:?}: a locked row is skipped");
        }
        {
            let mut other = database.begin().await.unwrap();
            let refused = Book::query_on(&mut other)
                .unwrap()
                .where_eq("id", first.id)
                .unwrap()
                .lock_for_update()
                .no_wait()
                .first()
                .await;
            assert!(refused.is_err(), "{driver:?}: NOWAIT fails on a locked row");
        }
        holder.commit().await.unwrap();
        // Released: a shared lock now succeeds.
        let mut reader = database.begin().await.unwrap();
        let shared = Book::query_on(&mut reader)
            .unwrap()
            .where_eq("id", first.id)
            .unwrap()
            .lock_for_share()
            .first()
            .await
            .unwrap();
        assert!(shared.is_some(), "{driver:?}");
        reader.commit().await.unwrap();
    }

    // Raw fragments (a literal SQL with bound values) and a derived table.
    // Placeholders of raw fragments and builder conditions renumber together.
    let lowered = Author::find()
        .unwrap()
        .where_ne("name", "nobody")
        .unwrap()
        .where_raw("LOWER(it_authors.name) = ?", ["ada"])
        .unwrap()
        .where_gt("id", 0_i64)
        .unwrap()
        .count(&database)
        .await
        .unwrap();
    assert_eq!(lowered, 1, "{driver:?}");
    let latest = nakara_database::QueryBuilder::from_table("it_books")
        .unwrap()
        .select(["author_id"])
        .unwrap()
        .max_as("id", "newest")
        .unwrap()
        .where_ne("title", "never")
        .unwrap()
        .group_by(["author_id"])
        .unwrap()
        .subquery();
    let newest = nakara_database::QueryBuilder::from_subquery(latest, "latest")
        .unwrap()
        .where_gt("newest", 0_i64)
        .unwrap()
        .order_by_asc("author_id")
        .unwrap()
        .into_model::<Newest>()
        .all(&database)
        .await
        .unwrap();
    assert_eq!(newest.len(), 2, "{driver:?}");
    assert_eq!(newest[0].newest, second.id, "{driver:?}");

    // Counts match the rows returned.
    let joined = database
        .table("it_authors")
        .unwrap()
        .left_join("it_books", "id", "author_id")
        .unwrap();
    assert_eq!(joined.clone().count().await.unwrap(), 3);
    assert_eq!(joined.get().await.unwrap().len(), 3);
    let grouped = database
        .table("it_books")
        .unwrap()
        .select(["author_id"])
        .unwrap()
        .group_by(["author_id"])
        .unwrap();
    assert_eq!(grouped.clone().count().await.unwrap(), 2, "{driver:?}");
    assert_eq!(grouped.get().await.unwrap().len(), 2);
    let distinct = database
        .table("it_books")
        .unwrap()
        .select(["author_id"])
        .unwrap()
        .distinct();
    assert_eq!(distinct.count().await.unwrap(), 2, "{driver:?}");

    let page = Book::query_on(&database)
        .unwrap()
        .order_by_asc("id")
        .unwrap()
        .paginate_page(PageRequest::new(2, 2).unwrap())
        .await
        .unwrap();
    assert_eq!((page.total, page.items.len()), (3, 1));

    // A dropped transaction rolls back; a committed one persists.
    {
        let mut transaction = database.begin().await.unwrap();
        let mut book = new_book(ada.id, "Rolled back");
        book.save_on(&mut transaction).await.unwrap();
        assert!(book.id > 0);
        let inside = Book::query_on(&mut transaction)
            .unwrap()
            .where_eq("title", "Rolled back")
            .unwrap()
            .count()
            .await
            .unwrap();
        assert_eq!(inside, 1, "{driver:?}: transaction sees its own insert");
    }
    assert_eq!(Book::query_on(&database).unwrap().count().await.unwrap(), 3);

    let committed = database
        .transaction(|trx| {
            Box::pin(async move {
                let mut book = new_book(lin.id, "Committed");
                book.save_on(&mut *trx).await?;
                Ok::<_, nakara_database::DatabaseError>(book.id)
            })
        })
        .await
        .unwrap();
    assert!(
        Book::query_on(&database)
            .unwrap()
            .find(committed)
            .await
            .unwrap()
            .is_some()
    );

    // Delete by model; delete inside the filter guard of a transaction.
    assert_eq!(second.delete_on(&database).await.unwrap(), 1);
    assert_eq!(Book::query_on(&database).unwrap().count().await.unwrap(), 3);

    drop_tables(&database).await;
}

async fn scalar_aggregates(database: Database) {
    let driver = database.driver();
    database
        .execute_trusted("DROP TABLE IF EXISTS it_amounts")
        .await
        .unwrap();
    database
        .execute_trusted(
            "CREATE TABLE it_amounts (id INTEGER PRIMARY KEY, amount INTEGER NOT NULL)",
        )
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO it_amounts VALUES (1, 2), (2, 3), (3, 7)")
        .await
        .unwrap();
    let table = || database.table("it_amounts").unwrap();
    assert_eq!(
        table().sum("amount").await.unwrap(),
        Some(12.0),
        "{driver:?}"
    );
    assert_eq!(
        table().average("amount").await.unwrap(),
        Some(4.0),
        "{driver:?}"
    );
    assert_eq!(
        table().min("amount").await.unwrap(),
        Some(2.0),
        "{driver:?}"
    );
    assert_eq!(
        table().max("amount").await.unwrap(),
        Some(7.0),
        "{driver:?}"
    );
    let none = table().where_eq("amount", 99_i64).unwrap();
    assert_eq!(none.sum("amount").await.unwrap(), None, "{driver:?}");
    database
        .execute_trusted("DROP TABLE it_amounts")
        .await
        .unwrap();
}

async fn constraint_errors(database: Database) {
    use nakara_database::DatabaseError;
    let driver = database.driver();
    database
        .execute_trusted("DROP TABLE IF EXISTS it_constraints")
        .await
        .unwrap();
    database
        .execute_trusted(
            "CREATE TABLE it_constraints (id INTEGER PRIMARY KEY, a VARCHAR(9) NOT NULL, \
             b VARCHAR(9), CONSTRAINT it_constraints_ab UNIQUE (a, b))",
        )
        .await
        .unwrap();
    database
        .execute_trusted("INSERT INTO it_constraints VALUES (1, 'x', 'y')")
        .await
        .unwrap();
    let duplicate = database
        .execute_trusted("INSERT INTO it_constraints VALUES (2, 'x', 'y')")
        .await
        .unwrap_err();
    let missing = database
        .execute_trusted("INSERT INTO it_constraints (id, a) VALUES (3, NULL)")
        .await
        .unwrap_err();
    database
        .execute_trusted("DROP TABLE it_constraints")
        .await
        .unwrap();
    match duplicate {
        DatabaseError::UniqueViolation {
            constraint,
            columns,
        } => match driver {
            DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                assert_eq!(constraint.as_deref(), Some("it_constraints_ab"));
            }
            _ => assert_eq!(columns, ["a", "b"], "{driver:?}"),
        },
        other => panic!("{driver:?}: expected a unique violation, got {other:?}"),
    }
    match missing {
        DatabaseError::NotNullViolation { column } => {
            assert_eq!(column.as_deref(), Some("a"), "{driver:?}");
        }
        other => panic!("{driver:?}: expected a not-null violation, got {other:?}"),
    }
}

#[tokio::test]
async fn orm_scenario_on_sqlite() {
    scenario(open(DatabaseDriver::Sqlite, "sqlite::memory:").await).await;
    constraint_errors(open(DatabaseDriver::Sqlite, "sqlite::memory:").await).await;
    scalar_aggregates(open(DatabaseDriver::Sqlite, "sqlite::memory:").await).await;
}

#[tokio::test]
async fn orm_scenario_on_postgres() {
    let Ok(url) = std::env::var("NAKARA_TEST_POSTGRES_URL") else {
        return;
    };
    scenario(open(DatabaseDriver::Postgres, &url).await).await;
    constraint_errors(open(DatabaseDriver::Postgres, &url).await).await;
    scalar_aggregates(open(DatabaseDriver::Postgres, &url).await).await;
}

#[tokio::test]
async fn orm_scenario_on_mysql() {
    let Ok(url) = std::env::var("NAKARA_TEST_MYSQL_URL") else {
        return;
    };
    scenario(open(DatabaseDriver::Mariadb, &url).await).await;
    constraint_errors(open(DatabaseDriver::Mariadb, &url).await).await;
    scalar_aggregates(open(DatabaseDriver::Mariadb, &url).await).await;
}
