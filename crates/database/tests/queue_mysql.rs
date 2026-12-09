//! Runs the SQL queue against a real MySQL or MariaDB server with many pooled
//! connections. Skipped unless `NAKARA_TEST_SQL_URL` (or `NAKARA_TEST_MYSQL_URL`) is set; a `postgres://` URL runs them on Postgres, for example
//! `mysql://root:secret@127.0.0.1:33399/nakara_test`.
#![cfg(all(feature = "queue", any(feature = "mysql", feature = "postgres")))]

use std::{collections::HashSet, sync::Arc, time::Duration};

use tokio::sync::OnceCell;

use nakara_database::migration::{Migration, Migrator, SchemaBlueprint, SchemaOperation};
use nakara_database::{ConnectionConfig, Database, DatabaseDriver, SqlQueueDatabase, connect_pool};
use nakara_queue::{DatabaseQueue, Envelope, FailedJob, Outcome, Queue};

/// The migration `make:queue-table` generates, with a table and name per test.
struct CreateJobs {
    name: &'static str,
    table: &'static str,
}

impl Migration for CreateJobs {
    fn name(&self) -> &'static str {
        self.name
    }

    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        let jobs = self.table;
        schema.create(jobs, |table| {
            table.id();
            table.text("payload").not_null();
            table.epoch_time("available_at").not_null();
            table.string("lease_token", 36).null();
            table.epoch_time("lease_until").not_null().default(0);
            table.epoch_time("failed_at").null();
            table.index(&format!("idx_{jobs}_available_at"), "available_at");
            table.index(&format!("idx_{jobs}_lease_token"), "lease_token");
        })
    }

    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.drop_table(self.table)
    }
}

const TABLES: [&str; 3] = ["mysql_jobs_a", "mysql_jobs_b", "mysql_jobs_c"];

/// Tests share one server and one `schema_migrations` table, so the first test
/// creates every table through a single `Migrator`. Each test then opens its
/// own pool, because a pool cannot outlive the runtime of the test that made it.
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
        connect_pool(&ConnectionConfig::new(driver).url(url).max_connections(12))
            .await
            .unwrap(),
    ))
}

async fn setup() -> bool {
    let Some(database) = connect().await else {
        eprintln!("NAKARA_TEST_SQL_URL is not set; skipping");
        return false;
    };
    for table in TABLES {
        database
            .execute_trusted(&format!("DROP TABLE IF EXISTS {table}"))
            .await
            .unwrap();
    }
    let _ = database
        .execute_trusted("DELETE FROM schema_migrations WHERE name LIKE '20261208_%'")
        .await;
    let migrations: Vec<Box<dyn Migration>> = [
        ("20261208_000001_create_mysql_jobs_a", TABLES[0]),
        ("20261208_000002_create_mysql_jobs_b", TABLES[1]),
        ("20261208_000003_create_mysql_jobs_c", TABLES[2]),
    ]
    .into_iter()
    .map(|(name, table)| Box::new(CreateJobs { name, table }) as Box<dyn Migration>)
    .collect();
    Migrator::new(migrations)
        .unwrap()
        .up(&database)
        .await
        .unwrap();
    true
}

async fn queue(table: &'static str) -> Option<(Arc<DatabaseQueue>, Database)> {
    if !*SETUP.get_or_init(setup).await {
        return None;
    }
    let database = connect().await?;
    database
        .execute_trusted(&format!("DELETE FROM {table}"))
        .await
        .unwrap();
    let sql = SqlQueueDatabase::new(database.clone(), None);
    Some((
        Arc::new(DatabaseQueue::new(Arc::new(sql), None, table)),
        database,
    ))
}

fn job(id: &str) -> Envelope {
    Envelope {
        id: id.into(),
        name: "probe".into(),
        correlation_id: Default::default(),
        payload: serde_json::json!({"n": 1}),
        attempts: 0,
        max_attempts: 3,
        last_error: None,
    }
}

const LEASE: Duration = Duration::from_secs(60);

#[tokio::test]
async fn the_generated_migration_works_and_jobs_move_through_their_states() {
    let Some((queue, _)) = queue("mysql_jobs_a").await else {
        return;
    };
    assert!(queue.claim(LEASE).await.unwrap().is_none());
    queue.push(&job("a")).await.unwrap();
    queue.push(&job("b")).await.unwrap();
    let a = queue.claim(LEASE).await.unwrap().unwrap();
    assert!(a.raw.contains("\"a\""), "oldest first");
    let b = queue.claim(LEASE).await.unwrap().unwrap();
    assert!(queue.claim(LEASE).await.unwrap().is_none());
    assert!(queue.finish(&a, Outcome::Ack).await.unwrap());
    assert!(!queue.finish(&a, Outcome::Ack).await.unwrap());
    assert!(
        queue
            .finish(&b, Outcome::Fail(b.raw.clone()))
            .await
            .unwrap()
    );
    let stats = queue.stats().await.unwrap();
    assert_eq!((stats.ready, stats.leased, stats.failed), (0, 0, 1));
    assert!(matches!(
        queue.failed().await.unwrap()[0],
        FailedJob::Job(_)
    ));
    assert_eq!(queue.retry(Some("b")).await.unwrap(), 1);
    let again = queue.claim(LEASE).await.unwrap().unwrap();
    assert!(queue.finish(&again, Outcome::Ack).await.unwrap());
}

#[tokio::test]
async fn expired_leases_and_future_retries_follow_the_clock() {
    let Some((queue, _)) = queue("mysql_jobs_b").await else {
        return;
    };
    queue.push(&job("a")).await.unwrap();
    let stale = queue.claim(Duration::ZERO).await.unwrap().unwrap();
    let fresh = queue.claim(LEASE).await.unwrap().expect("lease expired");
    assert!(!queue.finish(&stale, Outcome::Ack).await.unwrap());
    let later = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 60_000;
    let retry = Outcome::Retry {
        raw: fresh.raw.clone(),
        due_millis: later,
    };
    assert!(queue.finish(&fresh, retry).await.unwrap());
    assert!(queue.claim(LEASE).await.unwrap().is_none(), "not due yet");
    assert_eq!(queue.stats().await.unwrap().delayed, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_workers_on_separate_connections_never_share_a_job() {
    let Some((queue, _)) = queue("mysql_jobs_c").await else {
        return;
    };
    const JOBS: usize = 300;
    for i in 0..JOBS {
        queue.push(&job(&format!("j{i}"))).await.unwrap();
    }
    let mut tasks = Vec::new();
    for _ in 0..10 {
        let queue = queue.clone();
        tasks.push(tokio::spawn(async move {
            let mut got = Vec::new();
            while let Some(claim) = queue.claim(LEASE).await.unwrap() {
                let id = serde_json::from_str::<Envelope>(&claim.raw).unwrap().id;
                assert!(queue.finish(&claim, Outcome::Ack).await.unwrap());
                got.push(id);
            }
            got
        }));
    }
    let mut all = Vec::new();
    for task in tasks {
        all.extend(task.await.unwrap());
    }
    let unique: HashSet<_> = all.iter().cloned().collect();
    assert_eq!(all.len(), unique.len(), "a job was handed to two workers");
    assert_eq!(unique.len(), JOBS, "every job ran exactly once");
    let stats = queue.stats().await.unwrap();
    assert_eq!((stats.ready, stats.leased, stats.failed), (0, 0, 0));
}
