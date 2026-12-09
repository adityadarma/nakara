// Compiled as a child module to retain access to crate-private details.
use std::sync::{Arc, Mutex};

use super::*;

tokio::task_local! {
    static CURRENT: &'static str;
}

/// Sets a task-local around the work, like the database module does.
struct Named(&'static str);

impl TaskScope for Named {
    fn enter<'a>(&'a self, work: ScopedFuture<'a>) -> ScopedFuture<'a> {
        Box::pin(CURRENT.scope(self.0, work))
    }
}

/// Records when it is entered, to show nesting order.
struct Recorder(&'static str, Arc<Mutex<Vec<&'static str>>>);

impl TaskScope for Recorder {
    fn enter<'a>(&'a self, work: ScopedFuture<'a>) -> ScopedFuture<'a> {
        Box::pin(async move {
            self.1.lock().unwrap().push(self.0);
            work.await;
        })
    }
}

fn current() -> &'static str {
    CURRENT.try_with(|name| *name).unwrap_or("none")
}

#[tokio::test]
async fn without_scopes_the_future_just_runs() {
    assert_eq!(Container::new().scoped(async { current() }).await, "none");
}

#[tokio::test]
async fn work_sees_the_scope_and_returns_its_output() {
    let mut container = Container::new();
    container.bind(TaskScopes::new().with(Named("a")));
    assert_eq!(container.scoped(async { current() }).await, "a");
    // The scope ends with the work.
    assert_eq!(current(), "none");
}

#[tokio::test]
async fn concurrent_containers_keep_their_own_scope() {
    let mut first = Container::new();
    first.bind(TaskScopes::new().with(Named("first")));
    let mut second = Container::new();
    second.bind(TaskScopes::new().with(Named("second")));
    let (a, b) = tokio::join!(
        first.scoped(async {
            tokio::task::yield_now().await;
            current()
        }),
        second.scoped(async {
            tokio::task::yield_now().await;
            current()
        }),
    );
    assert_eq!((a, b), ("first", "second"));
}

#[tokio::test]
async fn scopes_nest_in_registration_order() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut container = Container::new();
    container.bind(
        TaskScopes::new()
            .with(Recorder("outer", log.clone()))
            .with(Recorder("inner", log.clone())),
    );
    container.scoped(async {}).await;
    assert_eq!(*log.lock().unwrap(), ["outer", "inner"]);
}
