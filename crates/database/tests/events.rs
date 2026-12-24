#![cfg(feature = "sqlite")]

use std::sync::{Arc, Mutex};

use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, DatabaseEvent, QueryOperation, connect_pool,
};

async fn database() -> (Database, Arc<Mutex<Vec<DatabaseEvent>>>) {
    let database = Database::new(
        connect_pool(
            &ConnectionConfig::new(DatabaseDriver::Sqlite)
                .url("sqlite::memory:")
                .max_connections(1),
        )
        .await
        .unwrap(),
    );
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    database
        .pool()
        .events()
        .listen(move |event| sink.lock().unwrap().push(event.clone()));
    (database, events)
}

fn queries(events: &Mutex<Vec<DatabaseEvent>>) -> Vec<nakara_database::QueryExecuted> {
    events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            DatabaseEvent::QueryExecuted(query) => Some(query.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn query_events_carry_sql_rows_and_duration_but_not_values() {
    let (db, events) = database().await;
    db.execute_trusted("CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL)")
        .await
        .unwrap();
    db.insert_into("notes")
        .unwrap()
        .value("body", "secret-value")
        .unwrap()
        .execute()
        .await
        .unwrap();
    let rows = db
        .fetch_all(
            "SELECT id FROM notes WHERE body = ?",
            ["secret-value".into()],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);

    let queries = queries(&events);
    assert_eq!(queries.len(), 3);
    assert_eq!(queries[0].operation, QueryOperation::Execute);
    assert!(queries[0].sql.starts_with("CREATE TABLE notes"));
    assert_eq!(queries[1].operation, QueryOperation::Execute);
    assert_eq!(queries[1].rows, Some(1));
    assert_eq!(queries[1].binds, 1);
    let fetch = &queries[2];
    assert_eq!(fetch.operation, QueryOperation::Fetch);
    assert_eq!(fetch.sql, "SELECT id FROM notes WHERE body = ?");
    assert_eq!(fetch.rows, Some(1));
    assert_eq!(fetch.connection, "default");
    assert_eq!(fetch.driver, DatabaseDriver::Sqlite);
    assert!(!fetch.transaction && !fetch.failed());
    assert!(
        queries
            .iter()
            .all(|query| !format!("{query:?}").contains("secret-value")),
        "bound values must not appear in events"
    );
}

#[tokio::test]
async fn failed_queries_report_an_error_without_rows() {
    let (db, events) = database().await;
    assert!(db.fetch_all("SELECT * FROM missing", []).await.is_err());
    let queries = queries(&events);
    assert_eq!(queries.len(), 1);
    assert!(queries[0].failed());
    assert_eq!(queries[0].rows, None);
}

#[tokio::test]
async fn transaction_events_wrap_its_queries() {
    let (db, events) = database().await;
    db.execute_trusted("CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL)")
        .await
        .unwrap();
    events.lock().unwrap().clear();

    let mut trx = db.begin().await.unwrap();
    trx.execute("INSERT INTO notes (body) VALUES (?)", ["a".into()])
        .await
        .unwrap();
    trx.commit().await.unwrap();

    let trx = db.begin().await.unwrap();
    trx.rollback().await.unwrap();

    let events = events.lock().unwrap();
    assert!(matches!(events[0], DatabaseEvent::TransactionBegan { .. }));
    match &events[1] {
        DatabaseEvent::QueryExecuted(query) => assert!(query.transaction),
        other => panic!("expected a query, got {other:?}"),
    }
    assert!(matches!(
        events[2],
        DatabaseEvent::TransactionCommitted { .. }
    ));
    assert!(matches!(events[3], DatabaseEvent::TransactionBegan { .. }));
    assert!(matches!(
        events[4],
        DatabaseEvent::TransactionRolledBack { .. }
    ));
}

#[tokio::test]
async fn a_panicking_listener_does_not_fail_the_query() {
    let (db, _) = database().await;
    db.pool().events().listen(|_| panic!("listener bug"));
    assert_eq!(db.execute_trusted("SELECT 1").await.unwrap(), 0);
}

#[tokio::test]
async fn config_switch_defaults_to_off_and_turns_delivery_on() {
    use nakara_database::{DatabaseConfig, open_pools};

    let connection = || ConnectionConfig::new(DatabaseDriver::Sqlite).url("sqlite::memory:");
    for (config, expected) in [
        (
            DatabaseConfig::new("main").connection("main", connection()),
            0,
        ),
        (
            DatabaseConfig::new("main")
                .connection("main", connection())
                .events(true),
            1,
        ),
    ] {
        assert_eq!(config.events_enabled().unwrap(), expected == 1);
        let pools = open_pools(&config).await.unwrap();
        let seen = Arc::new(Mutex::new(0));
        let sink = seen.clone();
        pools.listen(move |_| *sink.lock().unwrap() += 1);
        let db = Database::new(pools.default_pool().clone());
        db.execute_trusted("SELECT 1").await.unwrap();
        assert_eq!(*seen.lock().unwrap(), expected);
    }
}
