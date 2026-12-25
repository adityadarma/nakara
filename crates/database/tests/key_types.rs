//! UUID and ULID primary keys, and epoch timestamps, through `table.uuid()` /
//! `table.ulid()` migrations and the `Model` derive.
//!
//! SQLite always runs. PostgreSQL and MySQL/MariaDB run when
//! `NAKARA_TEST_POSTGRES_URL` / `NAKARA_TEST_MYSQL_URL` point at a disposable
//! server. The test creates `it_key_*` tables through a migration and rolls
//! it back.

extern crate nakara_database as nakara;

use nakara_database::migration::{Migration, Migrator, SchemaBlueprint, SchemaOperation};
use nakara_database::{
    Conditions, ConnectionConfig, Database, DatabaseDriver, Model, connect_pool,
};

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "it_key_uuid", primary_key_type = "uuid", inputs = "prefixed")]
struct UuidItem {
    id: uuid::Uuid,
    name: String,
    #[column(auto_create)]
    created_at: i64,
    #[column(auto_update)]
    updated_at: i64,
    #[column(soft_delete)]
    deleted_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "it_key_ulid", primary_key_type = "ulid", inputs = "prefixed")]
struct UlidItem {
    id: ulid::Ulid,
    owner_id: uuid::Uuid,
    name: String,
    #[column(auto_create)]
    created_at: i64,
    #[column(auto_update)]
    updated_at: i64,
    #[column(soft_delete)]
    deleted_at: Option<i64>,
}

struct CreateKeyTables;

impl Migration for CreateKeyTables {
    fn name(&self) -> &'static str {
        "20261224_000001_create_it_key_tables"
    }

    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        let mut operations = schema.create("it_key_uuid", |table| {
            table.uuid("id").primary_key();
            table.string("name", 100).not_null();
            table.epoch_timestamps();
            table.epoch_soft_deletes();
        });
        operations.extend(schema.create("it_key_ulid", |table| {
            table.ulid("id").primary_key();
            table.uuid("owner_id");
            table.string("name", 100).not_null();
            table.epoch_timestamps();
            table.epoch_soft_deletes();
        }));
        operations
    }

    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        let mut operations = schema.drop_table("it_key_ulid");
        operations.extend(schema.drop_table("it_key_uuid"));
        operations
    }
}

async fn open(driver: DatabaseDriver, url: &str) -> Database {
    let config = ConnectionConfig::new(driver)
        .url(url.to_owned())
        .max_connections(if url.starts_with("sqlite") { 1 } else { 4 });
    Database::new(connect_pool(&config).await.unwrap())
}

async fn scenario(database: Database) {
    let driver = database.driver();
    let migrator = Migrator::new(vec![Box::new(CreateKeyTables)]).unwrap();
    // The server tests share one `schema_migrations` table; drop rows their
    // migrations left behind, which this migrator does not know.
    let _ = database
        .execute_trusted("DELETE FROM schema_migrations WHERE name LIKE '20261208_%'")
        .await;
    let _ = migrator.rollback(&database).await;
    migrator.up(&database).await.unwrap();

    let result = exercise(&database).await;
    migrator.rollback(&database).await.unwrap();
    if let Err(message) = result {
        panic!("{driver:?}: {message}");
    }
}

async fn exercise(database: &Database) -> Result<(), String> {
    let fail = |step: &str, error: nakara_database::DatabaseError| format!("{step}: {error:?}");

    // A nil key is generated on create (UUID v7) and read back unchanged.
    let created = UuidItem {
        id: uuid::Uuid::nil(),
        name: "first".into(),
        created_at: 0,
        updated_at: 0,
        deleted_at: None,
    }
    .create_on(database)
    .await
    .map_err(|e| fail("uuid create", e))?;
    if created.id.is_nil() || created.id.get_version_num() != 7 {
        return Err(format!("uuid not generated as v7: {}", created.id));
    }
    if created.created_at <= 0 || created.updated_at <= 0 {
        return Err("epoch timestamps were not filled".into());
    }

    let found = UuidItem::query_on(database)
        .map_err(|e| fail("uuid query", e))?
        .find(created.id)
        .await
        .map_err(|e| fail("uuid find", e))?
        .ok_or("uuid row not found by its key")?;
    if found != created {
        return Err(format!("uuid round trip differs: {found:?} != {created:?}"));
    }

    // Update by key.
    let mut changed = found;
    changed.name = "renamed".into();
    changed
        .save_on(database)
        .await
        .map_err(|e| fail("uuid update", e))?;
    let stored = UuidItem::query_on(database)
        .map_err(|e| fail("uuid query", e))?
        .find(created.id)
        .await
        .map_err(|e| fail("uuid find after update", e))?
        .ok_or("uuid row vanished after update")?;
    if stored.name != "renamed" || stored.created_at != created.created_at {
        return Err(format!("uuid update not stored: {stored:?}"));
    }

    // Soft delete with an epoch column hides the row and restores it.
    changed
        .delete_on(database)
        .await
        .map_err(|e| fail("uuid soft delete", e))?;
    let visible = UuidItem::find()
        .map_err(|e| fail("uuid find", e))?
        .count(database)
        .await
        .map_err(|e| fail("uuid count", e))?;
    let trashed = UuidItem::find()
        .map_err(|e| fail("uuid find", e))?
        .only_trashed()
        .count(database)
        .await
        .map_err(|e| fail("uuid count trashed", e))?;
    if (visible, trashed) != (0, 1) {
        return Err(format!(
            "soft delete counts: visible {visible}, trashed {trashed}"
        ));
    }
    changed
        .restore_on(database)
        .await
        .map_err(|e| fail("uuid restore", e))?;

    // ULID key with a UUID foreign key.
    let owner = created.id;
    let ulid_item = UlidItem {
        id: ulid::Ulid::nil(),
        owner_id: owner,
        name: "ulid".into(),
        created_at: 0,
        updated_at: 0,
        deleted_at: None,
    }
    .create_on(database)
    .await
    .map_err(|e| fail("ulid create", e))?;
    if ulid_item.id == ulid::Ulid::nil() {
        return Err("ulid not generated".into());
    }
    let by_owner = UlidItem::find()
        .map_err(|e| fail("ulid find", e))?
        .where_eq("owner_id", owner)
        .map_err(|e| fail("ulid where owner", e))?
        .all(database)
        .await
        .map_err(|e| fail("ulid by owner", e))?;
    if by_owner != [ulid_item.clone()] {
        return Err(format!("ulid by uuid foreign key: {by_owner:?}"));
    }
    let by_key = UlidItem::query_on(database)
        .map_err(|e| fail("ulid query", e))?
        .find(ulid_item.id)
        .await
        .map_err(|e| fail("ulid find by key", e))?;
    if by_key != Some(ulid_item) {
        return Err(format!("ulid round trip differs: {by_key:?}"));
    }

    // v7 and ULID keys sort by creation time.
    let mut ids = Vec::new();
    for index in 0..3 {
        let item = UuidItem {
            id: uuid::Uuid::nil(),
            name: format!("ordered{index}"),
            created_at: 0,
            updated_at: 0,
            deleted_at: None,
        }
        .create_on(database)
        .await
        .map_err(|e| fail("ordered create", e))?;
        ids.push(item.id);
    }
    let mut sorted = ids.clone();
    sorted.sort();
    if sorted != ids {
        return Err("v7 keys are not monotonic".into());
    }
    Ok(())
}

#[tokio::test]
async fn key_types_on_sqlite() {
    scenario(open(DatabaseDriver::Sqlite, "sqlite::memory:").await).await;
}

#[tokio::test]
async fn key_types_on_postgres() {
    let Ok(url) = std::env::var("NAKARA_TEST_POSTGRES_URL") else {
        return;
    };
    scenario(open(DatabaseDriver::Postgres, &url).await).await;
}

#[tokio::test]
async fn key_types_on_mysql() {
    let Ok(url) = std::env::var("NAKARA_TEST_MYSQL_URL") else {
        return;
    };
    scenario(open(DatabaseDriver::Mariadb, &url).await).await;
}
