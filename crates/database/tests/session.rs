#![cfg(feature = "session")]

use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, SqlSessionDatabase, connect_pool,
};
use nakara_session::{PRUNE_BATCH, SessionDatabase, SessionTarget};

async fn database() -> Database {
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
        .execute_trusted(
            "CREATE TABLE web_sessions (id CHAR(64) PRIMARY KEY, payload TEXT NOT NULL, expires_at BIGINT NOT NULL)",
        )
        .await
        .unwrap();
    database
}

fn target() -> SessionTarget<'static> {
    SessionTarget {
        connection: None,
        table: "web_sessions",
    }
}

#[tokio::test]
async fn reads_replaces_and_destroys_rows() {
    let sessions = SqlSessionDatabase::new(database().await, None);
    let key = "a".repeat(64);
    assert_eq!(sessions.read(target(), &key).await.unwrap(), None);
    sessions
        .write(target(), &key, "{\"a\":1}", 100)
        .await
        .unwrap();
    sessions
        .write(target(), &key, "{\"a\":2}", 200)
        .await
        .unwrap();
    let found = sessions.read(target(), &key).await.unwrap().unwrap();
    assert_eq!(
        (found.payload.as_str(), found.expires_at),
        ("{\"a\":2}", 200)
    );
    sessions.destroy(target(), &key).await.unwrap();
    sessions.destroy(target(), &key).await.unwrap();
    assert_eq!(sessions.read(target(), &key).await.unwrap(), None);
}

#[tokio::test]
async fn prunes_expired_rows_in_batches_and_keeps_live_ones() {
    let sessions = SqlSessionDatabase::new(database().await, None);
    let count = 2 * PRUNE_BATCH + 7;
    for index in 0..count {
        sessions
            .write(target(), &format!("{index:064x}"), "{}", 10)
            .await
            .unwrap();
    }
    let live = "f".repeat(64);
    sessions.write(target(), &live, "{}", 1_000).await.unwrap();
    assert_eq!(sessions.prune(target(), 10).await.unwrap(), count);
    assert!(sessions.read(target(), &live).await.unwrap().is_some());
    assert_eq!(sessions.prune(target(), 10).await.unwrap(), 0);
}

#[tokio::test]
async fn unknown_connection_names_fail_without_leaking_settings() {
    let sessions = SqlSessionDatabase::new(database().await, None);
    let error = sessions
        .read(
            SessionTarget {
                connection: Some("audit"),
                table: "web_sessions",
            },
            &"a".repeat(64),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("audit"), "{error}");
}

/// Same definition `make:session-table` generates.
struct CreateSessionsTable;

impl nakara_database::migration::Migration for CreateSessionsTable {
    fn name(&self) -> &'static str {
        "20261206_000001_create_sessions_table"
    }

    fn up(
        &self,
        schema: &nakara_database::migration::SchemaBlueprint,
    ) -> Vec<nakara_database::migration::SchemaOperation> {
        schema.create("sessions", |table| {
            table.fixed_string("id", 64).not_null().primary_key();
            table.text("payload").not_null();
            table.epoch_time("expires_at").not_null();
            table.index("idx_sessions_expires_at", "expires_at");
        })
    }

    fn down(
        &self,
        schema: &nakara_database::migration::SchemaBlueprint,
    ) -> Vec<nakara_database::migration::SchemaOperation> {
        schema.drop_table("sessions")
    }
}

#[tokio::test]
async fn generated_migration_creates_a_usable_sessions_table() {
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
        nakara_database::migration::Migrator::new(vec![Box::new(CreateSessionsTable)]).unwrap();
    assert_eq!(migrator.up(&database).await.unwrap().len(), 1);
    let sessions = SqlSessionDatabase::new(database, None);
    let target = SessionTarget {
        connection: None,
        table: "sessions",
    };
    let key = "b".repeat(64);
    sessions.write(target, &key, "{}", 50).await.unwrap();
    sessions.write(target, &key, "{\"a\":1}", 60).await.unwrap();
    let found = sessions.read(target, &key).await.unwrap().unwrap();
    assert_eq!(
        (found.payload.as_str(), found.expires_at),
        ("{\"a\":1}", 60)
    );
}
