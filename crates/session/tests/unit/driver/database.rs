// Compiled as a child module to retain access to crate-private details.
use std::{collections::HashMap, sync::Mutex};

use nakara_core::{Configuration, Container};

use super::*;
use crate::{DatabaseDriverConfig, PRUNE_BATCH, SessionConfig, SessionManager};

type Row = (Option<String>, String, String);

/// In-memory stand-in for an application's own `SessionDatabase`. It shows
/// the driver needs no SQL library.
#[derive(Default)]
struct FakeDatabase {
    rows: Mutex<HashMap<Row, StoredSession>>,
}

fn row(target: SessionTarget<'_>, key: &str) -> Row {
    (
        target.connection.map(str::to_owned),
        target.table.to_owned(),
        key.to_owned(),
    )
}

impl SessionDatabase for FakeDatabase {
    fn read<'a>(
        &'a self,
        target: SessionTarget<'a>,
        key: &'a str,
    ) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async move { Ok(self.rows.lock().unwrap().get(&row(target, key)).cloned()) })
    }

    fn write<'a>(
        &'a self,
        target: SessionTarget<'a>,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()> {
        Box::pin(async move {
            self.rows.lock().unwrap().insert(
                row(target, key),
                StoredSession {
                    payload: payload.to_owned(),
                    expires_at,
                },
            );
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, target: SessionTarget<'a>, key: &'a str) -> SessionFuture<'a, ()> {
        Box::pin(async move {
            self.rows.lock().unwrap().remove(&row(target, key));
            Ok(())
        })
    }

    fn prune<'a>(&'a self, target: SessionTarget<'a>, before: i64) -> SessionFuture<'a, u64> {
        Box::pin(async move {
            let mut rows = self.rows.lock().unwrap();
            let count = rows.len();
            rows.retain(|(connection, table, _), session| {
                connection.as_deref() != target.connection
                    || table != target.table
                    || session.expires_at > before
            });
            Ok((count - rows.len()) as u64)
        })
    }
}

fn store(database: &Arc<FakeDatabase>) -> DatabaseSessionStore {
    DatabaseSessionStore::new(database.clone(), None, "web_sessions")
}

#[tokio::test]
async fn reads_writes_and_expires_through_the_session_database() {
    let database = Arc::new(FakeDatabase::default());
    super::super::test_support::exercise(&store(&database)).await;
    assert!(
        database.rows.lock().unwrap().is_empty(),
        "expired rows are removed on read"
    );
}

#[tokio::test]
async fn prunes_through_the_session_database() {
    let database = Arc::new(FakeDatabase::default());
    super::super::test_support::exercise_prune(&store(&database), 2 * PRUNE_BATCH + 7).await;
}

#[tokio::test]
async fn passes_the_configured_table_and_connection() {
    let database = Arc::new(FakeDatabase::default());
    let config = SessionConfig::new("database").driver(
        "database",
        DatabaseDriverConfig::new()
            .table("web_sessions")
            .connection("audit"),
    );
    let mut container = Container::new();
    container.bind(SessionDatabaseService(database.clone()));
    let manager = SessionManager::builder(config).build(&container).unwrap();
    let session = manager.load(None).await.unwrap();
    session.put("user", 1).unwrap();
    assert!(manager.save(&session).await.unwrap().is_some());

    let rows = database.rows.lock().unwrap();
    let (connection, table, _) = rows.keys().next().unwrap();
    assert_eq!(connection.as_deref(), Some("audit"));
    assert_eq!(table, "web_sessions");
}

#[test]
fn explains_a_missing_session_database() {
    let config = SessionConfig::new("database").driver("database", DatabaseDriverConfig::new());
    let error = SessionManager::builder(config)
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(error.contains("SessionDatabaseService"), "{error}");
}

#[test]
fn rejects_an_invalid_connection_name() {
    assert!(
        SessionConfig::new("database")
            .driver(
                "database",
                DatabaseDriverConfig::new().connection("Bad-Name")
            )
            .validate()
            .is_err()
    );
}
