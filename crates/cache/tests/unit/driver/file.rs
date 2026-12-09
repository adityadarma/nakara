// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::{get_json, set_json};

#[tokio::test]
async fn stores_expires_and_deletes_files() {
    let directory = std::env::temp_dir().join(format!(
        "nakara-file-cache-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let cache = FileCache::new(&directory);
    assert_eq!(cache.get("missing").await.unwrap(), None);
    set_json(&cache, "user:1", &vec![1, 2], Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(
        get_json::<Vec<i32>>(&cache, "user:1").await.unwrap(),
        Some(vec![1, 2])
    );
    cache
        .set("bytes", b"a\nb".to_vec(), Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(cache.get("bytes").await.unwrap(), Some(b"a\nb".to_vec()));
    cache.set("old", vec![1], Duration::ZERO).await.unwrap();
    assert_eq!(cache.get("old").await.unwrap(), None);
    assert!(!cache.path("old").exists(), "expired file deleted");
    cache.delete("user:1").await.unwrap();
    cache.delete("user:1").await.unwrap();
    assert_eq!(cache.get("user:1").await.unwrap(), None);
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn clear_and_prune_touch_only_this_stores_entries() {
    let root = std::env::temp_dir().join(format!(
        "nakara-file-cache-clear-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let cache = FileCache::new(root.join("cache"));
    let other = FileCache::new(root.join("other"));
    assert_eq!(cache.clear().await.unwrap(), 0, "missing directory");
    for key in ["a", "b"] {
        cache
            .set(key, vec![1], Duration::from_secs(60))
            .await
            .unwrap();
    }
    cache.set("old", vec![1], Duration::ZERO).await.unwrap();
    other
        .set("a", vec![2], Duration::from_secs(60))
        .await
        .unwrap();
    // Files the store did not write, including a 64-character name
    // that is not hex and a nested directory.
    std::fs::write(root.join("cache/.gitignore"), "*\n").unwrap();
    std::fs::write(root.join("cache").join("z".repeat(64)), "keep").unwrap();
    std::fs::create_dir_all(root.join("cache/nested")).unwrap();
    let corrupt = root.join("cache").join("0".repeat(64));
    std::fs::write(&corrupt, "not an entry").unwrap();
    let temporary = root
        .join("cache")
        .join(format!("{}.tmp-{}", "1".repeat(64), "2".repeat(32)));
    std::fs::write(&temporary, "partial").unwrap();

    // Expired and corrupt entries go; a fresh temporary file stays.
    assert_eq!(cache.prune().await.unwrap(), 2);
    assert!(!corrupt.exists());
    assert!(temporary.exists());
    assert_eq!(cache.get("a").await.unwrap(), Some(vec![1]));

    assert_eq!(cache.clear().await.unwrap(), 2);
    assert_eq!(cache.get("a").await.unwrap(), None);
    assert!(!temporary.exists());
    assert!(root.join("cache/.gitignore").exists());
    assert!(root.join("cache").join("z".repeat(64)).exists());
    assert!(root.join("cache/nested").is_dir());
    assert_eq!(other.get("a").await.unwrap(), Some(vec![2]));
    std::fs::remove_dir_all(root).unwrap();
}
