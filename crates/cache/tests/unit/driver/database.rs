// Compiled as a child module to retain access to crate-private details.
use std::{collections::HashMap, sync::Mutex};

use nakara_core::Container;

use super::*;
use crate::{CacheConfig, CacheManager, DatabaseStoreConfig, get_json, set_json};

type Row = (Option<String>, String, String);

/// In-memory stand-in for an application's own `CacheDatabase`. It shows the
/// store needs no SQL library, so any ORM can back it.
#[derive(Default)]
struct FakeDatabase {
    rows: Mutex<HashMap<Row, StoredEntry>>,
}

fn row(target: CacheTarget<'_>, key: &str) -> Row {
    (
        target.connection.map(str::to_owned),
        target.table.to_owned(),
        key.to_owned(),
    )
}

fn same_table(row: &Row, target: CacheTarget<'_>) -> bool {
    row.0.as_deref() == target.connection && row.1 == target.table
}

impl CacheDatabase for FakeDatabase {
    fn read<'a>(
        &'a self,
        target: CacheTarget<'a>,
        key: &'a str,
    ) -> CacheFuture<'a, Option<StoredEntry>> {
        Box::pin(async move { Ok(self.rows.lock().unwrap().get(&row(target, key)).cloned()) })
    }

    fn write<'a>(
        &'a self,
        target: CacheTarget<'a>,
        key: &'a str,
        entry: StoredEntry,
    ) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            self.rows.lock().unwrap().insert(row(target, key), entry);
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, target: CacheTarget<'a>, key: &'a str) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            self.rows.lock().unwrap().remove(&row(target, key));
            Ok(())
        })
    }

    fn clear<'a>(&'a self, target: CacheTarget<'a>) -> CacheFuture<'a, u64> {
        Box::pin(async move {
            let mut rows = self.rows.lock().unwrap();
            let before = rows.len();
            rows.retain(|row, _| !same_table(row, target));
            Ok((before - rows.len()) as u64)
        })
    }

    fn prune<'a>(&'a self, target: CacheTarget<'a>, before: i64) -> CacheFuture<'a, u64> {
        Box::pin(async move {
            let mut rows = self.rows.lock().unwrap();
            let count = rows.len();
            rows.retain(|row, entry| !same_table(row, target) || entry.expires_at > before);
            Ok((count - rows.len()) as u64)
        })
    }
}

fn manager(database: Arc<FakeDatabase>) -> CacheManager {
    let mut container = Container::new();
    container.bind(CacheDatabaseService(database));
    CacheManager::builder(
        CacheConfig::new("db").store(
            "db",
            DatabaseStoreConfig::new()
                .table("app_cache")
                .connection("audit"),
        ),
    )
    .build(&container)
    .unwrap()
}

#[tokio::test]
async fn a_custom_service_backs_the_database_store() {
    let database = Arc::new(FakeDatabase::default());
    let cache = manager(database.clone()).default_store();
    assert_eq!(cache.get("missing").await.unwrap(), None);
    set_json(&*cache, "user:1", &vec![1, 2], Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(
        get_json::<Vec<i32>>(&*cache, "user:1").await.unwrap(),
        Some(vec![1, 2])
    );
    cache.delete("user:1").await.unwrap();
    assert_eq!(cache.get("user:1").await.unwrap(), None);
}

#[tokio::test]
async fn the_service_sees_the_configured_target_and_a_hashed_key() {
    let database = Arc::new(FakeDatabase::default());
    let cache = manager(database.clone()).default_store();
    cache
        .set("secret-key", vec![7], Duration::from_secs(60))
        .await
        .unwrap();
    let rows = database.rows.lock().unwrap();
    let ((connection, table, key), _) = rows.iter().next().unwrap();
    assert_eq!(connection.as_deref(), Some("audit"));
    assert_eq!(table, "app_cache");
    assert_eq!(key.len(), 64, "SHA-256 hex, not the cache key");
    assert!(!key.contains("secret"));
}

#[tokio::test]
async fn expired_entries_read_as_missing_and_are_removed() {
    let database = Arc::new(FakeDatabase::default());
    let cache = manager(database.clone()).default_store();
    cache.set("old", vec![1], Duration::ZERO).await.unwrap();
    assert_eq!(database.rows.lock().unwrap().len(), 1);
    assert_eq!(cache.get("old").await.unwrap(), None);
    assert!(database.rows.lock().unwrap().is_empty(), "removed on read");
}

#[tokio::test]
async fn prune_removes_only_expired_and_clear_removes_the_whole_table() {
    let database = Arc::new(FakeDatabase::default());
    let cache = manager(database.clone()).default_store();
    cache.set("old", vec![1], Duration::ZERO).await.unwrap();
    cache
        .set("live", vec![2], Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(cache.prune().await.unwrap(), 1);
    assert_eq!(cache.get("live").await.unwrap(), Some(vec![2]));
    // A row of another table survives `clear`.
    database.rows.lock().unwrap().insert(
        (None, "other".into(), "k".into()),
        StoredEntry {
            value: vec![9],
            expires_at: i64::MAX,
        },
    );
    assert_eq!(cache.clear().await.unwrap(), 1);
    assert_eq!(database.rows.lock().unwrap().len(), 1);
}
