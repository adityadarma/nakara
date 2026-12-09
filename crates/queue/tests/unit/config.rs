// Compiled as a child module to retain access to crate-private details.
use nakara_core::{Configuration, env};

use super::*;

fn config() -> QueueConfig {
    QueueConfig::new("redis")
        .connection("redis", RedisQueueConfig::new())
        .connection("sync", QueueConnectionConfig::Memory)
}

#[test]
fn defaults_and_validation() {
    assert!(QueueConfig::fallback().is_none());
    assert!(config().validate().is_ok());
    let settings = config().worker_settings().unwrap();
    assert_eq!(settings.job_timeout, Duration::from_secs(60));
    assert_eq!(settings.poll_interval, Duration::from_millis(500));
    assert_eq!(
        config()
            .job_timeout_secs(5)
            .worker_settings()
            .unwrap()
            .job_timeout,
        Duration::from_secs(5)
    );
    assert!(config().job_timeout(Duration::ZERO).validate().is_err());
    let missing = "NAKARA_QUEUE_TEST_SURELY_UNSET_VARIABLE";
    assert_eq!(config().job_timeout_secs(env::parse(missing)), config());
    assert_eq!(
        QueueConfig::new(env::string(missing))
            .validate()
            .unwrap_err(),
        "default is required"
    );
    assert!(
        QueueConfig::new("sqs")
            .validate()
            .unwrap_err()
            .contains("default connection `sqs` is not defined")
    );
    let bad = |c: QueueConnectionConfig| config().connection("other", c).validate().unwrap_err();
    assert!(bad(RedisQueueConfig::new().connection("Bad").into()).contains("connection `other`"));
    assert!(bad(RedisQueueConfig::new().namespace("a b").into()).contains("namespace"));
    assert!(bad(QueueConnectionConfig::Custom("redis".into())).contains("custom kind"));
    assert!(
        config()
            .connection("sqs", QueueConnectionConfig::Custom("sqs".into()))
            .validate()
            .is_ok()
    );
    assert_eq!(
        RedisQueueConfig::new().namespace_name(),
        Ok("nakara".into())
    );
}
