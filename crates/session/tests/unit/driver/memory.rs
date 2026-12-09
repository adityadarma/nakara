// Compiled as a child module to retain access to crate-private details.
use super::*;

#[tokio::test]
async fn memory_store() {
    super::super::test_support::exercise(&MemoryStore::new()).await;
    super::super::test_support::exercise_prune(&MemoryStore::new(), 50).await;
}
