// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn validates_store_and_ttls() {
    assert!(ScheduleConfig::new("missing").validate().is_err());
    assert!(
        ScheduleConfig::default()
            .lease_seconds(2)
            .validate()
            .is_err()
    );
    assert!(
        ScheduleConfig::default()
            .occurrence_seconds(59)
            .validate()
            .is_err()
    );
    let custom_redis = ScheduleConfig::default()
        .store("custom_redis", ScheduleStoreConfig::Custom("redis".into()));
    #[cfg(feature = "redis")]
    assert!(custom_redis.validate().is_err());
    #[cfg(not(feature = "redis"))]
    assert!(custom_redis.validate().is_ok());
}
