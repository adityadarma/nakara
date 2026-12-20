// Compiled as a child module to retain access to crate-private details.
use nakara_core::Container;

use super::*;
use crate::{CacheConfig, CacheManager, RedisStoreConfig, get_json, set_json};

#[test]
fn finds_the_client_by_name_or_default() {
    let config = |connection: Option<&str>| {
        let mut store = RedisStoreConfig::new();
        if let Some(name) = connection {
            store = store.connection(name);
        }
        CacheConfig::new("redis").store("redis", store)
    };
    let error = CacheManager::builder(config(None))
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(error.contains("RedisProvider"), "{error}");
    let client = Client::open("redis://127.0.0.1:1/0").unwrap();
    let mut container = Container::new();
    container.bind_named("cache", client);
    assert!(
        CacheManager::builder(config(Some("cache")))
            .build(&container)
            .is_ok()
    );
}

#[tokio::test]
async fn unreachable_server_fails_without_leaking_details() {
    let cache = RedisCache::new(Client::open("redis://:secret@127.0.0.1:1/0").unwrap(), "t:");
    let error = cache.get("a").await.unwrap_err().to_string();
    assert!(error.starts_with("redis cache:"), "{error}");
    assert!(!error.contains("secret"));
}

/// Needs a server: `NAKARA_TEST_REDIS_URL=redis://127.0.0.1:6379`.
#[tokio::test]
async fn caches_in_redis_with_expiry() {
    let Ok(url) = std::env::var("NAKARA_TEST_REDIS_URL") else {
        return;
    };
    let prefix = format!("test_cache:{}:", uuid::Uuid::new_v4().simple());
    let cache = RedisCache::new(Client::open(url.as_str()).unwrap(), prefix.as_str());
    set_json(&cache, "a", &42, Duration::from_millis(200))
        .await
        .unwrap();
    assert_eq!(get_json::<i32>(&cache, "a").await.unwrap(), Some(42));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(get_json::<i32>(&cache, "a").await.unwrap(), None);
    cache
        .set("b", vec![1], Duration::from_secs(5))
        .await
        .unwrap();
    cache.delete("b").await.unwrap();
    assert_eq!(cache.get("b").await.unwrap(), None);
}

#[test]
fn clear_pattern_escapes_glob_characters() {
    let client = Client::open("redis://127.0.0.1:1/0").unwrap();
    assert_eq!(RedisCache::new(client.clone(), "app:").pattern(), "app:*");
    assert_eq!(
        RedisCache::new(client, r"a*b?[c]\:").pattern(),
        r"a\*b\?\[c\]\\:*"
    );
}

#[tokio::test]
async fn prune_is_unsupported() {
    let cache = RedisCache::new(Client::open("redis://127.0.0.1:1/0").unwrap(), "t:");
    let error = cache.prune().await.unwrap_err();
    let unsupported = error.downcast_ref::<crate::Unsupported>().unwrap();
    assert_eq!(unsupported.operation, Operation::Prune);
}

/// Needs a server: `NAKARA_TEST_REDIS_URL=redis://127.0.0.1:6379`. Clears
/// one prefix in database 14 and checks that a similar prefix there and
/// the same prefix in database 15 keep their keys.
#[tokio::test]
async fn clear_removes_only_this_prefix_and_database() {
    let Ok(url) = std::env::var("NAKARA_TEST_REDIS_URL") else {
        return;
    };
    let database = |number: i64| {
        let mut info = redis::IntoConnectionInfo::into_connection_info(url.as_str()).unwrap();
        info.redis.db = number;
        Client::open(info).unwrap()
    };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let prefix = format!("test_clear:{id}:a*");
    let cache = RedisCache::new(database(14), prefix.as_str());
    let similar = RedisCache::new(database(14), format!("test_clear:{id}:ab"));
    let elsewhere = RedisCache::new(database(15), prefix.as_str());
    for index in 0..1_200 {
        cache
            .set(&format!("k{index}"), vec![1], Duration::from_secs(60))
            .await
            .unwrap();
    }
    similar
        .set("k", vec![2], Duration::from_secs(60))
        .await
        .unwrap();
    elsewhere
        .set("k", vec![3], Duration::from_secs(60))
        .await
        .unwrap();

    assert_eq!(cache.clear().await.unwrap(), 1_200);
    assert_eq!(cache.get("k0").await.unwrap(), None);
    assert_eq!(similar.get("k").await.unwrap(), Some(vec![2]));
    assert_eq!(elsewhere.get("k").await.unwrap(), Some(vec![3]));
    assert_eq!(cache.clear().await.unwrap(), 0);
    similar.clear().await.unwrap();
    elsewhere.clear().await.unwrap();
}
