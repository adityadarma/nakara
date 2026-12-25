// Compiled as child module to retain access to crate-private details.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use super::*;

struct UserRegistered {
    name: &'static str,
}

struct OrderPlaced;

fn counter() -> (
    Arc<AtomicUsize>,
    impl Fn(Arc<OrderPlaced>) -> std::future::Ready<()>,
) {
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let listener = move |_: Arc<OrderPlaced>| {
        counted.fetch_add(1, Ordering::SeqCst);
        std::future::ready(())
    };
    (count, listener)
}

#[tokio::test]
async fn listeners_run_in_registration_order_and_are_awaited() {
    let emitter = Emitter::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    for label in ["first", "second"] {
        let seen = seen.clone();
        emitter.on(move |event: Arc<UserRegistered>| {
            let seen = seen.clone();
            async move {
                tokio::task::yield_now().await;
                seen.lock().unwrap().push((label, event.name));
            }
        });
    }
    emitter.emit(UserRegistered { name: "ana" }).await;
    assert_eq!(*seen.lock().unwrap(), [("first", "ana"), ("second", "ana")]);
}

#[tokio::test]
async fn listeners_only_receive_their_own_event_type() {
    let emitter = Emitter::new();
    let (count, listener) = counter();
    emitter.on(listener);
    emitter.emit(UserRegistered { name: "ana" }).await;
    assert_eq!(count.load(Ordering::SeqCst), 0);
    emitter.emit(OrderPlaced).await;
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn once_runs_for_a_single_event() {
    let emitter = Emitter::new();
    let (count, listener) = counter();
    emitter.once(listener);
    assert_eq!(emitter.listener_count::<OrderPlaced>(), 1);
    emitter.emit(OrderPlaced).await;
    emitter.emit(OrderPlaced).await;
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(!emitter.has_listeners::<OrderPlaced>());
}

#[tokio::test]
async fn off_removes_only_that_listener() {
    let emitter = Emitter::new();
    let (removed_count, removed) = counter();
    let (kept_count, kept) = counter();
    let id = emitter.on(removed);
    emitter.on(kept);
    assert!(emitter.off(id));
    assert!(!emitter.off(id));
    emitter.emit(OrderPlaced).await;
    assert_eq!(removed_count.load(Ordering::SeqCst), 0);
    assert_eq!(kept_count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn clear_removes_every_listener_of_a_type() {
    let emitter = Emitter::new();
    let (count, listener) = counter();
    emitter.on(listener);
    emitter.on(|_: Arc<UserRegistered>| async {});
    emitter.clear::<OrderPlaced>();
    emitter.emit(OrderPlaced).await;
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert!(emitter.has_listeners::<UserRegistered>());
}

#[tokio::test]
async fn a_panicking_listener_does_not_stop_the_others() {
    let emitter = Emitter::new();
    let (count, listener) = counter();
    emitter.on(|_: Arc<OrderPlaced>| -> std::future::Ready<()> { panic!("before the future") });
    emitter.on(|_: Arc<OrderPlaced>| async { panic!("inside the future") });
    emitter.on(listener);
    emitter.emit(OrderPlaced).await;
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn clones_share_listeners() {
    let emitter = Emitter::new();
    let (count, listener) = counter();
    emitter.clone().on(listener);
    emitter.emit(OrderPlaced).await;
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn emitting_without_listeners_does_nothing() {
    Emitter::new().emit(OrderPlaced).await;
}

async fn welcome(event: Arc<UserRegistered>) {
    assert_eq!(event.name, "ana");
}

#[tokio::test]
async fn a_plain_async_fn_is_a_listener() {
    let emitter = Emitter::new();
    emitter.on(welcome);
    emitter.once(welcome);
    emitter.emit(UserRegistered { name: "ana" }).await;
    assert_eq!(emitter.listener_count::<UserRegistered>(), 1);
}
