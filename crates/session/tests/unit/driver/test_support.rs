// Compiled as a child module to retain access to crate-private details.
use super::*;

/// Write, read, replace, expire, and destroy through any store.
pub(crate) async fn exercise(store: &dyn SessionStore) {
    let key = "a".repeat(64);
    assert_eq!(store.read(&key).await.unwrap(), None);
    store.write(&key, "{\"a\":1}", now() + 60).await.unwrap();
    store.write(&key, "{\"a\":2}", now() + 90).await.unwrap();
    let found = store.read(&key).await.unwrap().unwrap();
    assert_eq!(found.payload, "{\"a\":2}");
    assert!(found.expires_at > now() + 60);

    let expired = "b".repeat(64);
    store.write(&expired, "{}", now() - 1).await.unwrap();
    assert_eq!(store.read(&expired).await.unwrap(), None);

    store.destroy(&key).await.unwrap();
    store.destroy(&key).await.unwrap();
    assert_eq!(store.read(&key).await.unwrap(), None);
}

/// `count` expired sessions, two live ones, and one that expires
/// exactly at `before`: prune removes the expired ones and the one at
/// `before`, in more than one batch, and keeps the live ones.
pub(crate) async fn exercise_prune(store: &dyn SessionStore, count: u64) {
    let before = now();
    for index in 0..count {
        store
            .write(
                &format!("{index:064x}"),
                "{}",
                before - 1 - index as i64 % 50,
            )
            .await
            .unwrap();
    }
    let edge = "e".repeat(64);
    store.write(&edge, "{}", before).await.unwrap();
    let live = ["a".repeat(64), "b".repeat(64)];
    for key in &live {
        store
            .write(key, "{\"live\":true}", before + 3_600)
            .await
            .unwrap();
    }
    assert_eq!(store.prune(before).await.unwrap(), count + 1);
    for key in &live {
        assert!(
            store.read(key).await.unwrap().is_some(),
            "live session kept"
        );
    }
    assert_eq!(store.prune(before).await.unwrap(), 0);
}

struct Basic;
impl SessionStore for Basic {
    fn read<'a>(&'a self, _: &'a str) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async { Ok(None) })
    }
    fn write<'a>(&'a self, _: &'a str, _: &'a str, _: i64) -> SessionFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn destroy<'a>(&'a self, _: &'a str) -> SessionFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn stores_without_prune_report_unsupported() {
    let error = Basic.prune(now()).await.unwrap_err();
    assert!(error.is_unsupported());
    assert_eq!(
        error.to_string(),
        "session: prune is not supported: this store does not implement it"
    );
    assert!(!SessionError::new("x").is_unsupported());
}
