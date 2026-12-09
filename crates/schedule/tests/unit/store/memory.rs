// Compiled as a child module to retain access to crate-private details.
use super::*;

#[tokio::test]
async fn claims_expire_and_only_owner_changes_a_lease() {
    let store = MemoryScheduleStore::new();
    assert!(
        store
            .claim_occurrence("task:minute", "a", Duration::from_millis(20))
            .await
            .unwrap()
    );
    assert!(
        !store
            .claim_occurrence("task:minute", "b", Duration::from_secs(1))
            .await
            .unwrap()
    );
    tokio::time::sleep(Duration::from_millis(25)).await;
    assert!(
        store
            .claim_occurrence("task:minute", "b", Duration::from_secs(1))
            .await
            .unwrap()
    );

    assert!(
        store
            .acquire_lease("task", "a", Duration::from_millis(30))
            .await
            .unwrap()
    );
    assert!(
        !store
            .acquire_lease("task", "b", Duration::from_secs(1))
            .await
            .unwrap()
    );
    assert!(
        !store
            .renew_lease("task", "b", Duration::from_secs(1))
            .await
            .unwrap()
    );
    assert!(!store.release_lease("task", "b").await.unwrap());
    assert!(
        store
            .renew_lease("task", "a", Duration::from_secs(1))
            .await
            .unwrap()
    );
    assert!(store.release_lease("task", "a").await.unwrap());
}
