// Compiled as a child module to retain access to crate-private details.
use nakara_core::Container;

use super::*;
use crate::{RedisScheduleStoreConfig, ScheduleStoreConfig};

#[test]
fn factory_resolves_a_named_client() {
    let config =
        ScheduleStoreConfig::Redis(RedisScheduleStoreConfig::new().connection("scheduler"));
    let container = Container::new();
    let context = ScheduleStoreContext::new("redis", &config, &container);
    assert!(
        RedisScheduleStore::factory(&context)
            .err()
            .unwrap()
            .contains("scheduler")
    );
    let mut container = Container::new();
    container.bind_named("scheduler", Client::open("redis://127.0.0.1:1/0").unwrap());
    let context = ScheduleStoreContext::new("redis", &config, &container);
    assert!(RedisScheduleStore::factory(&context).is_ok());
}

#[tokio::test]
async fn claims_and_leases_are_atomic_and_owner_checked() {
    let Ok(url) = std::env::var("NAKARA_TEST_REDIS_URL") else {
        return;
    };
    let namespace = format!("nakara-schedule-test:{}", nakara_core::CorrelationId::new());
    let store = RedisScheduleStore::new(Client::open(url).unwrap(), &namespace);
    assert!(store.distributed());
    assert!(
        store
            .claim_occurrence("occurrence", "a", Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert!(
        !store
            .claim_occurrence("occurrence", "b", Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert!(
        store
            .acquire_lease("overlap", "a", Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert!(
        !store
            .acquire_lease("overlap", "b", Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert!(
        !store
            .renew_lease("overlap", "b", Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert!(!store.release_lease("overlap", "b").await.unwrap());
    assert!(
        store
            .renew_lease("overlap", "a", Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert!(store.release_lease("overlap", "a").await.unwrap());
    let _: i32 = redis::cmd("DEL")
        .arg(store.key("occurrence"))
        .query_async(&mut store.connection().await.unwrap())
        .await
        .unwrap();
}

#[tokio::test]
async fn unreachable_server_has_no_url_or_credentials() {
    let store = RedisScheduleStore::new(
        Client::open("redis://:supersecret@127.0.0.1:1/0").unwrap(),
        "test",
    );
    let error = store
        .claim_occurrence("x", "y", Duration::from_secs(1))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.starts_with("redis schedule store:"), "{error}");
    assert!(!error.contains("supersecret"));
}
