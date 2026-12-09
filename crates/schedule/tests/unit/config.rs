// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn timezone_is_manual_at_application_level() {
    let config = ScheduleConfig::new("array")
        .store("array", ScheduleStoreConfig::Memory)
        .timezone("Asia/Jakarta");
    assert_eq!(config.timezone_value().unwrap(), chrono_tz::Asia::Jakarta);
    assert!(config.validate().is_ok());
    assert_eq!(
        ScheduleConfig::default().timezone_value().unwrap(),
        chrono_tz::UTC
    );
    assert!(
        ScheduleConfig::default()
            .timezone("Not/A_Zone")
            .validate()
            .is_err()
    );
}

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
