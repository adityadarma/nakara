// Compiled as a child module to retain access to crate-private details.
use std::sync::Arc;

use super::*;
use crate::Worker;
use crate::worker::test_support::{
    Behavior, assert_unsafe_error_is_redacted, exercise, exercise_stats, only_job, probe,
};

#[tokio::test]
async fn memory_queue_behaves_like_every_driver() {
    let queue = Arc::new(MemoryQueue::new());
    let due = queue.clone();
    exercise(queue, move || {
        due.make_delayed_due();
        std::future::ready(())
    })
    .await;
}

#[tokio::test]
async fn unsafe_handler_errors_are_redacted_before_persistence() {
    assert_unsafe_error_is_redacted(Arc::new(MemoryQueue::new())).await;
}

#[tokio::test]
async fn memory_queue_counts_like_every_driver() {
    let queue = Arc::new(MemoryQueue::new());
    let due = queue.clone();
    exercise_stats(queue, move || {
        due.make_delayed_due();
        std::future::ready(())
    })
    .await;
}

#[tokio::test]
async fn unreadable_entries_fail_and_are_not_retried() {
    let queue = Arc::new(MemoryQueue::new());
    queue.state().ready.push_back("not json".into());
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
    let _ = only_job;
}

#[tokio::test]
async fn unreadable_entries_emit_an_event_with_their_size_only() {
    let queue = Arc::new(MemoryQueue::new());
    queue.state().ready.push_back("not json".into());
    let worker = Worker::new(queue, Duration::from_secs(1), Duration::from_millis(10));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    worker
        .events()
        .listen(move |event| sink.lock().unwrap().push(event.clone()));
    let (handlers, _) = probe(Behavior::Succeed);
    assert!(worker.work_once(&handlers).await.unwrap());
    assert!(matches!(
        seen.lock().unwrap().as_slice(),
        [crate::JobEvent::Unreadable { bytes: 8, .. }]
    ));
}
