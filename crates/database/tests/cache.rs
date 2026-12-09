#![cfg(feature = "cache")]

use std::{sync::Arc, time::Duration};

use nakara_cache::{Cache, CacheDatabaseService, DatabaseCache, get_json, set_json};
use nakara_database::{ConnectionConfig, Database, DatabaseDriver, SqlCacheDatabase, connect_pool};

async fn store(table: &str) -> (DatabaseCache, Database) {
    let database = Database::new(
        connect_pool(
            &ConnectionConfig::new(DatabaseDriver::Sqlite)
                .url("sqlite::memory:")
                .max_connections(1),
        )
        .await
        .unwrap(),
    );
    database
        .execute_trusted(&format!(
            "CREATE TABLE {table} (key CHAR(64) PRIMARY KEY, value TEXT NOT NULL, expires_at BIGINT NOT NULL)"
        ))
        .await
        .unwrap();
    let service = CacheDatabaseService(Arc::new(SqlCacheDatabase::new(database.clone(), None)));
    (DatabaseCache::new(service.0, None, table), database)
}

#[tokio::test]
async fn stores_replaces_expires_and_deletes_entries() {
    let (cache, _) = store("cache_a").await;
    assert_eq!(cache.get("missing").await.unwrap(), None);
    set_json(&cache, "user:1", &vec![1, 2], Duration::from_secs(60))
        .await
        .unwrap();
    set_json(&cache, "user:1", &vec![3], Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(
        get_json::<Vec<i32>>(&cache, "user:1").await.unwrap(),
        Some(vec![3])
    );
    let binary = vec![0, 255, b'\n', 7];
    cache
        .set("bytes", binary.clone(), Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(cache.get("bytes").await.unwrap(), Some(binary));
    cache.set("old", vec![1], Duration::ZERO).await.unwrap();
    assert_eq!(cache.get("old").await.unwrap(), None);
    cache.delete("user:1").await.unwrap();
    cache.delete("user:1").await.unwrap();
    assert_eq!(cache.get("user:1").await.unwrap(), None);
}

#[tokio::test]
async fn prune_removes_only_expired_and_clear_removes_all() {
    let (cache, database) = store("cache_b").await;
    cache
        .set("live", vec![1], Duration::from_secs(60))
        .await
        .unwrap();
    cache.set("dead1", vec![1], Duration::ZERO).await.unwrap();
    cache.set("dead2", vec![1], Duration::ZERO).await.unwrap();
    assert_eq!(cache.prune().await.unwrap(), 2);
    assert_eq!(cache.get("live").await.unwrap(), Some(vec![1]));
    assert_eq!(cache.clear().await.unwrap(), 1);
    assert_eq!(cache.get("live").await.unwrap(), None);
    let _ = database;
}

#[tokio::test]
async fn unknown_connection_names_fail_with_the_name() {
    let (_, database) = store("cache_c").await;
    let service = SqlCacheDatabase::new(database, None);
    let cache = DatabaseCache::new(Arc::new(service), Some("audit".into()), "cache_c");
    let error = cache.get("k").await.unwrap_err().to_string();
    assert!(error.contains("audit"), "{error}");
}

/// Same definition `make:cache-table` generates.
struct CreateCacheTable;

impl nakara_database::migration::Migration for CreateCacheTable {
    fn name(&self) -> &'static str {
        "20261206_000001_create_cache_table"
    }

    fn up(
        &self,
        schema: &nakara_database::migration::SchemaBlueprint,
    ) -> Vec<nakara_database::migration::SchemaOperation> {
        schema.create("cache", |table| {
            table.fixed_string("key", 64).not_null().primary_key();
            table.text("value").not_null();
            table.epoch_time("expires_at").not_null();
            table.index("idx_cache_expires_at", "expires_at");
        })
    }

    fn down(
        &self,
        schema: &nakara_database::migration::SchemaBlueprint,
    ) -> Vec<nakara_database::migration::SchemaOperation> {
        schema.drop_table("cache")
    }
}

#[tokio::test]
async fn generated_migration_creates_a_usable_cache_table() {
    let database = Database::new(
        connect_pool(
            &ConnectionConfig::new(DatabaseDriver::Sqlite)
                .url("sqlite::memory:")
                .max_connections(1),
        )
        .await
        .unwrap(),
    );
    let migrator =
        nakara_database::migration::Migrator::new(vec![Box::new(CreateCacheTable)]).unwrap();
    assert_eq!(migrator.up(&database).await.unwrap().len(), 1);
    let service = CacheDatabaseService(Arc::new(SqlCacheDatabase::new(database, None)));
    let cache = DatabaseCache::new(service.0, None, "cache");
    set_json(&cache, "k", &vec![1], Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(
        get_json::<Vec<i32>>(&cache, "k").await.unwrap(),
        Some(vec![1])
    );
}
