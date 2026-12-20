// Compiled as a child module to retain access to crate-private details.
use std::collections::HashSet;

use nakara_core::Container;

use super::*;
use crate::worker::test_support::{
    Behavior, assert_unsafe_error_is_redacted, exercise, exercise_stats, only_job, probe,
};
use crate::{QueueConfig, QueueManager, RedisQueueConfig, Worker, dispatch};

#[test]
fn finds_the_client_by_name_or_default() {
    let config = |connection: Option<&str>| {
        let mut redis = RedisQueueConfig::new();
        if let Some(name) = connection {
            redis = redis.connection(name);
        }
        QueueConfig::new("redis").connection("redis", redis)
    };
    let error = QueueManager::builder(config(None))
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(error.contains("RedisProvider"), "{error}");
    let mut container = Container::new();
    container.bind_named("queue", Client::open("redis://127.0.0.1:1/0").unwrap());
    assert!(
        QueueManager::builder(config(Some("queue")))
            .build(&container)
            .is_ok()
    );
}

#[tokio::test]
async fn unreachable_server_fails_without_leaking_details() {
    let queue = RedisQueue::new(Client::open("redis://:secret@127.0.0.1:1/0").unwrap(), "t");
    let error = queue.failed().await.unwrap_err().to_string();
    assert!(error.starts_with("redis queue:"), "{error}");
    assert!(!error.contains("secret"));
}

// Run only when NAKARA_TEST_REDIS_URL points at a disposable Redis. Each
// test uses its own namespace and removes it.
fn queue() -> Option<Arc<RedisQueue>> {
    let Ok(url) = std::env::var("NAKARA_TEST_REDIS_URL") else {
        eprintln!("skipped: set NAKARA_TEST_REDIS_URL to run Redis queue tests");
        return None;
    };
    let namespace = format!("nakara-test-{}", uuid::Uuid::new_v4());
    Some(Arc::new(RedisQueue::new(
        Client::open(url).unwrap(),
        &namespace,
    )))
}

async fn cleanup(queue: &RedisQueue) {
    let keys = &queue.keys;
    let _: () = queue
        .connection()
        .await
        .unwrap()
        .del(&[
            &keys.ready,
            &keys.delayed,
            &keys.leases,
            &keys.leased,
            &keys.failed,
            &keys.legacy_processing,
            &keys.legacy_dead,
        ])
        .await
        .unwrap();
}

async fn make_delayed_due(queue: &RedisQueue) {
    let mut connection = queue.connection().await.unwrap();
    let delayed: Vec<String> = connection.zrange(&queue.keys.delayed, 0, -1).await.unwrap();
    for raw in delayed {
        let _: () = connection.zadd(&queue.keys.delayed, raw, 0).await.unwrap();
    }
}

#[tokio::test]
async fn redis_queue_behaves_like_every_driver() {
    let Some(queue) = queue() else { return };
    let due = queue.clone();
    exercise(queue.clone(), move || {
        let due = due.clone();
        async move { make_delayed_due(&due).await }
    })
    .await;
    assert_unsafe_error_is_redacted(queue.clone()).await;
    cleanup(&queue).await;
}

#[tokio::test]
async fn redis_queue_counts_like_every_driver() {
    let Some(queue) = queue() else { return };
    let due = queue.clone();
    exercise_stats(queue.clone(), move || {
        let due = due.clone();
        async move { make_delayed_due(&due).await }
    })
    .await;
    cleanup(&queue).await;
}

#[tokio::test]
async fn concurrent_workers_never_claim_the_same_job() {
    let Some(queue) = queue() else { return };
    for _ in 0..50 {
        dispatch(queue.as_ref(), "probe", &(), 1).await.unwrap();
    }
    let workers: Vec<_> = (0..5)
        .map(|_| {
            let queue = queue.clone();
            tokio::spawn(async move {
                let mut claimed = Vec::new();
                while let Some(claim) = queue.claim(Duration::from_secs(30)).await.unwrap() {
                    claimed.push(serde_json::from_str::<Envelope>(&claim.raw).unwrap().id);
                }
                claimed
            })
        })
        .collect();
    let mut ids = Vec::new();
    for worker in workers {
        ids.extend(worker.await.unwrap());
    }
    let unique: HashSet<_> = ids.iter().collect();
    assert_eq!((ids.len(), unique.len()), (50, 50));
    cleanup(&queue).await;
}

#[tokio::test]
async fn unreadable_and_legacy_entries_are_handled() {
    let Some(queue) = queue() else { return };
    let mut connection = queue.connection().await.unwrap();
    let legacy = r#"{"id":"old","name":"probe","payload":{},"attempts":0,"max_attempts":1}"#;
    let _: () = connection
        .lpush(&queue.keys.legacy_processing, legacy)
        .await
        .unwrap();
    let _: () = connection
        .lpush(&queue.keys.legacy_dead, legacy)
        .await
        .unwrap();
    queue.prepare().await.unwrap();
    assert_eq!(only_job(queue.failed().await.unwrap()).id, "old");
    let _: () = connection
        .del(&[&queue.keys.ready, &queue.keys.failed])
        .await
        .unwrap();
    let _: () = connection
        .lpush(&queue.keys.ready, "not json")
        .await
        .unwrap();
    let worker = Worker::new(
        queue.clone(),
        Duration::from_secs(1),
        Duration::from_millis(10),
    );
    let (handlers, _) = probe(Behavior::Succeed);
    assert!(worker.work_once(&handlers).await.unwrap());
    assert_eq!(
        queue.failed().await.unwrap(),
        [FailedJob::Unreadable { bytes: 8 }]
    );
    assert_eq!(queue.retry(None).await.unwrap(), 0);
    cleanup(&queue).await;
}
