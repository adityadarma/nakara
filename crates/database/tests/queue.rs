#![cfg(feature = "queue")]

use std::{sync::Arc, time::Duration};

use nakara_database::{ConnectionConfig, Database, DatabaseDriver, SqlQueueDatabase, connect_pool};
use nakara_queue::{DatabaseQueue, Envelope, Outcome, Queue};

async fn queue(table: &str) -> (Arc<DatabaseQueue>, Database) {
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
            "CREATE TABLE {table} (id INTEGER PRIMARY KEY AUTOINCREMENT, payload TEXT NOT NULL, \
             available_at BIGINT NOT NULL, lease_token VARCHAR(36), lease_until BIGINT NOT NULL DEFAULT 0, \
             failed_at BIGINT)"
        ))
        .await
        .unwrap();
    let sql = SqlQueueDatabase::new(database.clone(), None);
    (
        Arc::new(DatabaseQueue::new(Arc::new(sql), None, table)),
        database,
    )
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
async fn jobs_come_out_oldest_first_and_ack_removes_them() {
    let (queue, _) = queue("jobs_a").await;
    assert!(queue.claim(LEASE).await.unwrap().is_none());
    queue.push(&job("a")).await.unwrap();
    queue.push(&job("b")).await.unwrap();
    let first = queue.claim(LEASE).await.unwrap().unwrap();
    assert!(first.raw.contains("\"a\""));
    let second = queue.claim(LEASE).await.unwrap().unwrap();
    assert!(second.raw.contains("\"b\""));
    assert!(
        queue.claim(LEASE).await.unwrap().is_none(),
        "both are leased"
    );
    assert!(queue.finish(&first, Outcome::Ack).await.unwrap());
    assert!(
        !queue.finish(&first, Outcome::Ack).await.unwrap(),
        "already settled"
    );
    let stats = queue.stats().await.unwrap();
    assert_eq!((stats.ready, stats.leased, stats.failed), (0, 1, 0));
}

#[tokio::test]
async fn retry_waits_until_due() {
    let (queue, _) = queue("jobs_b").await;
    queue.push(&job("a")).await.unwrap();
    let claim = queue.claim(LEASE).await.unwrap().unwrap();
    let later = nakara_now() + 60_000;
    let retry = Outcome::Retry {
        raw: claim.raw.clone(),
        due_millis: later,
    };
    assert!(queue.finish(&claim, retry).await.unwrap());
    assert!(queue.claim(LEASE).await.unwrap().is_none(), "not due yet");
    assert_eq!(queue.stats().await.unwrap().delayed, 1);

    let (queue, _) = self::queue("jobs_b2").await;
    queue.push(&job("a")).await.unwrap();
    let claim = queue.claim(LEASE).await.unwrap().unwrap();
    let retry = Outcome::Retry {
        raw: claim.raw.clone(),
        due_millis: 0,
    };
    assert!(queue.finish(&claim, retry).await.unwrap());
    assert!(
        queue.claim(LEASE).await.unwrap().is_some(),
        "a past due time is ready"
    );
}

#[tokio::test]
async fn failed_jobs_are_listed_and_retried_by_id() {
    let (queue, _) = queue("jobs_e").await;
    queue.push(&job("z")).await.unwrap();
    let claim = queue.claim(LEASE).await.unwrap().unwrap();
    assert!(
        queue
            .finish(&claim, Outcome::Fail(claim.raw.clone()))
            .await
            .unwrap()
    );
    assert_eq!(queue.stats().await.unwrap().failed, 1);
    assert!(
        queue.claim(LEASE).await.unwrap().is_none(),
        "failed jobs are not claimed"
    );
    assert!(matches!(
        queue.failed().await.unwrap()[0],
        nakara_queue::FailedJob::Job(_)
    ));
    assert_eq!(queue.retry(Some("nope")).await.unwrap(), 0);
    assert_eq!(queue.retry(Some("z")).await.unwrap(), 1);
    let stats = queue.stats().await.unwrap();
    assert_eq!((stats.ready, stats.failed), (1, 0));
}

#[tokio::test]
async fn an_expired_lease_hands_the_job_out_again_and_drops_the_old_outcome() {
    let (queue, _) = queue("jobs_c").await;
    queue.push(&job("a")).await.unwrap();
    let stale = queue.claim(Duration::ZERO).await.unwrap().unwrap();
    let fresh = queue.claim(LEASE).await.unwrap().expect("lease expired");
    assert_ne!(stale.token, fresh.token);
    assert!(!queue.finish(&stale, Outcome::Ack).await.unwrap());
    assert!(queue.finish(&fresh, Outcome::Ack).await.unwrap());
}

#[tokio::test]
async fn concurrent_workers_never_receive_the_same_job() {
    let (queue, _) = queue("jobs_d").await;
    for i in 0..20 {
        queue.push(&job(&format!("j{i}"))).await.unwrap();
    }
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let queue = queue.clone();
        tasks.push(tokio::spawn(async move {
            let mut got = Vec::new();
            while let Some(claim) = queue.claim(LEASE).await.unwrap() {
                got.push(claim.raw);
            }
            got
        }));
    }
    let mut all = Vec::new();
    for task in tasks {
        all.extend(task.await.unwrap());
    }
    let total = all.len();
    all.sort();
    all.dedup();
    assert_eq!((total, all.len()), (20, 20));
}

fn nakara_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[tokio::test]
async fn a_retried_job_can_later_fail() {
    let (queue, _) = queue("jobs_f").await;
    queue.push(&job("a")).await.unwrap();
    let first = queue.claim(LEASE).await.unwrap().unwrap();
    let retry = Outcome::Retry {
        raw: first.raw.clone(),
        due_millis: 0,
    };
    assert!(queue.finish(&first, retry).await.unwrap());
    let second = queue.claim(LEASE).await.unwrap().unwrap();
    assert_ne!(first.token, second.token);
    assert!(
        queue
            .finish(&second, Outcome::Fail(second.raw.clone()))
            .await
            .unwrap()
    );
    let stats = queue.stats().await.unwrap();
    assert_eq!((stats.ready, stats.leased, stats.failed), (0, 0, 1));
}
