// Compiled as a child module to retain access to crate-private details.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use super::*;

#[test]
fn listeners_receive_events_in_registration_order() {
    let bus = EventBus::<u32>::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    for name in ["first", "second"] {
        let seen = seen.clone();
        bus.listen(move |value| seen.lock().unwrap().push((name, *value)));
    }
    bus.emit(&7);
    assert_eq!(*seen.lock().unwrap(), [("first", 7), ("second", 7)]);
}

#[test]
fn clones_share_listeners() {
    let bus = EventBus::<u32>::new();
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    bus.clone().listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    bus.emit(&1);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn emit_with_builds_the_event_only_for_listeners() {
    let bus = EventBus::<u32>::new();
    let built = AtomicUsize::new(0);
    bus.emit_with(|| {
        built.fetch_add(1, Ordering::SeqCst);
        1
    });
    assert_eq!(built.load(Ordering::SeqCst), 0);
    bus.listen(|_| {});
    bus.emit_with(|| {
        built.fetch_add(1, Ordering::SeqCst);
        1
    });
    assert_eq!(built.load(Ordering::SeqCst), 1);
}

#[test]
fn a_panicking_listener_does_not_stop_the_others() {
    let bus = EventBus::<u32>::new();
    let count = Arc::new(AtomicUsize::new(0));
    bus.listen(|_| panic!("listener bug"));
    let counter = count.clone();
    bus.listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    bus.emit(&1);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn a_disabled_bus_keeps_listeners_but_never_calls_them() {
    let bus = EventBus::<u32>::new();
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    bus.listen(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let clone = bus.clone();
    bus.set_enabled(false);
    assert!(!clone.is_enabled(), "clones share the flag");
    bus.emit(&1);
    bus.emit_with(|| panic!("the event must not be built"));
    assert_eq!(count.load(Ordering::SeqCst), 0);
    bus.set_enabled(true);
    bus.emit(&1);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn a_listener_added_during_an_emit_is_heard_from_the_next_emit() {
    let bus = EventBus::<u32>::new();
    let count = Arc::new(AtomicUsize::new(0));
    let late = bus.clone();
    let counter = count.clone();
    bus.listen(move |_| {
        let counter = counter.clone();
        late.listen(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
    });
    bus.emit(&1);
    assert_eq!(
        count.load(Ordering::SeqCst),
        0,
        "the running emit is unchanged"
    );
    bus.emit(&1);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn call_listener_swallows_a_panic() {
    let ran = AtomicUsize::new(0);
    call_listener(|| panic!("listener bug"));
    call_listener(|| {
        ran.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}
