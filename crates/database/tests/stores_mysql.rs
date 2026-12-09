//! Cache and session stores against a real MySQL or MariaDB server. Skipped
//! unless `NAKARA_TEST_SQL_URL` (or `NAKARA_TEST_MYSQL_URL`) is set; a `postgres://` URL runs them on Postgres, for example
//! `mysql://root:secret@127.0.0.1:33399/nakara_test`.
#![cfg(all(
    feature = "cache",
    feature = "session",
    any(feature = "mysql", feature = "postgres")
))]

use std::{sync::Arc, time::Duration};

use nakara_cache::{Cache, DatabaseCache};
use nakara_database::migration::{Migration, Migrator, SchemaBlueprint, SchemaOperation};
use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, SqlCacheDatabase, SqlSessionDatabase, connect_pool,
};
use nakara_session::{SessionDatabase, SessionTarget};
use tokio::sync::OnceCell;

/// The tables `make:cache-table` and `make:session-table` generate.
struct CreateStores;

impl Migration for CreateStores {
    fn name(&self) -> &'static str {
        "20261208_000010_create_mysql_stores"
    }

    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        let mut operations = schema.create("mysql_cache", |table| {
            table.fixed_string("key", 64).not_null().primary_key();
            table.text("value").not_null();
            table.epoch_time("expires_at").not_null();
            table.index("idx_mysql_cache_expires_at", "expires_at");
        });
        operations.extend(schema.create("mysql_sessions", |table| {
            table.fixed_string("id", 64).not_null().primary_key();
            table.text("payload").not_null();
            table.epoch_time("expires_at").not_null();
            table.index("idx_mysql_sessions_expires_at", "expires_at");
        }));
        operations
    }

    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        let mut operations = schema.drop_table("mysql_cache");
        operations.extend(schema.drop_table("mysql_sessions"));
        operations
    }
}

static SETUP: OnceCell<bool> = OnceCell::const_new();

async fn connect() -> Option<Database> {
    let url = std::env::var("NAKARA_TEST_SQL_URL")
        .or_else(|_| std::env::var("NAKARA_TEST_MYSQL_URL"))
        .ok()?;
    let driver = if url.starts_with("postgres") {
        DatabaseDriver::Postgres
    } else {
        DatabaseDriver::Mariadb
    };
    Some(Database::new(
        connect_pool(&ConnectionConfig::new(driver).url(url).max_connections(4))
            .await
            .unwrap(),
    ))
}

async fn setup() -> bool {
    let Some(database) = connect().await else {
        eprintln!("NAKARA_TEST_SQL_URL is not set; skipping");
        return false;
    };
    for table in ["mysql_cache", "mysql_sessions"] {
        database
            .execute_trusted(&format!("DROP TABLE IF EXISTS {table}"))
            .await
            .unwrap();
    }
    let _ = database
        .execute_trusted("DELETE FROM schema_migrations WHERE name LIKE '20261208_%'")
        .await;
    Migrator::new(vec![Box::new(CreateStores)])
        .unwrap()
        .up(&database)
        .await
        .unwrap();
    true
}

async fn database(table: &str) -> Option<Database> {
    if !*SETUP.get_or_init(setup).await {
        return None;
    }
    let database = connect().await?;
    database
        .execute_trusted(&format!("DELETE FROM {table}"))
        .await
        .unwrap();
    Some(database)
}

#[tokio::test]
async fn cache_round_trips_values_prunes_and_clears() {
    let Some(db) = database("mysql_cache").await else {
        return;
    };
    let cache = DatabaseCache::new(
        Arc::new(SqlCacheDatabase::new(db, None)),
        None,
        "mysql_cache",
    );
    assert_eq!(cache.get("missing").await.unwrap(), None);
    let binary = vec![0, 255, b'\n', 7];
    cache
        .set("bytes", binary.clone(), Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(cache.get("bytes").await.unwrap(), Some(binary));
    cache.set("old", vec![1], Duration::ZERO).await.unwrap();
    assert_eq!(cache.get("old").await.unwrap(), None);
    cache.set("old2", vec![1], Duration::ZERO).await.unwrap();
    assert_eq!(cache.prune().await.unwrap(), 1);
    assert_eq!(cache.clear().await.unwrap(), 1);
}

fn target() -> SessionTarget<'static> {
    SessionTarget {
        connection: None,
        table: "mysql_sessions",
    }
}

#[tokio::test]
async fn sessions_round_trip_and_prune_in_batches() {
    let Some(db) = database("mysql_sessions").await else {
        return;
    };
    let sessions = SqlSessionDatabase::new(db, None);
    let id = "a".repeat(64);
    assert!(sessions.read(target(), &id).await.unwrap().is_none());
    sessions
        .write(target(), &id, "{\"user\":\"ana\"}", 1_000)
        .await
        .unwrap();
    let stored = sessions.read(target(), &id).await.unwrap().unwrap();
    assert_eq!(stored.payload, "{\"user\":\"ana\"}");
    assert_eq!(stored.expires_at, 1_000);
    for index in 0..5 {
        sessions
            .write(target(), &format!("{index:064x}"), "{}", 10)
            .await
            .unwrap();
    }
    assert_eq!(sessions.prune(target(), 10).await.unwrap(), 5);
    assert!(sessions.read(target(), &id).await.unwrap().is_some());
}
