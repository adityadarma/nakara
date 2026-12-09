// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::{get_json, set_json};

#[tokio::test]
async fn memory_expires_and_deletes() {
    let cache = MemoryCache::default();
    set_json(&cache, "a", &42, Duration::from_millis(10))
        .await
        .unwrap();
    assert_eq!(get_json::<i32>(&cache, "a").await.unwrap(), Some(42));
    tokio::time::sleep(Duration::from_millis(15)).await;
    assert_eq!(get_json::<i32>(&cache, "a").await.unwrap(), None);
    cache
        .set("b", vec![1], Duration::from_secs(1))
        .await
        .unwrap();
    cache.delete("b").await.unwrap();
    assert_eq!(cache.get("b").await.unwrap(), None);
}

#[tokio::test]
async fn memory_prunes_expired_entries_and_clears_all() {
    let cache = MemoryCache::default();
    cache.set("old", vec![1], Duration::ZERO).await.unwrap();
    cache
        .set("fresh", vec![2], Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(cache.prune().await.unwrap(), 1);
    assert_eq!(cache.get("fresh").await.unwrap(), Some(vec![2]));
    cache
        .set("other", vec![3], Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(cache.clear().await.unwrap(), 2);
    assert_eq!(cache.get("fresh").await.unwrap(), None);
    assert_eq!(cache.clear().await.unwrap(), 0);
}
