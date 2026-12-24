// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::worker::test_support::{Behavior, probe};

#[tokio::test]
async fn dispatches_to_the_default_and_builds_custom_kinds() {
    let config = QueueConfig::new("local")
        .connection("local", QueueConnectionConfig::Memory)
        .connection("sqs", QueueConnectionConfig::Custom("sqs".into()));
    let error = QueueManager::builder(config.clone())
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(
        error.contains("no driver registered for kind `sqs`"),
        "{error}"
    );
    #[derive(Debug)]
    struct ExtensionConfig(&'static str);
    impl nakara_core::Configuration for ExtensionConfig {}
    let app = nakara_core::Application::builder()
        .config(|| Ok::<_, String>(ExtensionConfig("typed")))
        .build()
        .await
        .unwrap();
    let mut container = Container::new();
    container.bind(app);
    let manager = QueueManager::builder(config)
        .extend("sqs", |ctx| {
            assert_eq!(ctx.name(), "sqs");
            assert_eq!(ctx.app_config::<ExtensionConfig>()?.0, "typed");
            Ok(Arc::new(MemoryQueue::new()) as Arc<dyn Queue>)
        })
        .build(&container)
        .unwrap();
    assert_eq!(manager.default_name(), "local");
    manager.dispatch("probe", &(), 1).await.unwrap();
    let (handlers, runs) = probe(Behavior::Succeed);
    let worker = manager.worker(None).unwrap();
    assert!(worker.work_once(&handlers).await.unwrap());
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(
        !manager
            .worker(Some("sqs"))
            .unwrap()
            .work_once(&handlers)
            .await
            .unwrap()
    );
    assert!(
        manager
            .worker(Some("nope"))
            .err()
            .unwrap()
            .to_string()
            .contains("not defined")
    );

    let base = QueueConfig::new("m").connection("m", QueueConnectionConfig::Memory);
    let error = |builder: QueueManagerBuilder| builder.build(&Container::new()).err().unwrap();
    assert!(
        error(QueueManager::builder(base.clone()).extend("sync", |_| unreachable!()))
            .contains("built in")
    );
    assert!(
        error(
            QueueManager::builder(base)
                .extend("x", |_| unreachable!())
                .extend("x", |_| unreachable!())
        )
        .contains("registered twice")
    );
}

#[cfg(not(feature = "redis"))]
#[test]
fn redis_kind_needs_a_factory_without_the_feature() {
    let config = QueueConfig::new("redis").connection("redis", crate::RedisQueueConfig::new());
    let error = QueueManager::builder(config)
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(
        error.contains("no driver registered for kind `redis`"),
        "{error}"
    );
}

#[test]
fn events_are_off_by_default_and_follow_the_config_switch() {
    let build = |config: QueueConfig| {
        QueueManager::builder(config)
            .build(&Container::new())
            .unwrap()
    };
    let config = || QueueConfig::new("sync").connection("sync", QueueConnectionConfig::Memory);
    assert!(!build(config()).events().is_enabled());
    let manager = build(config().events(true));
    assert!(manager.events().is_enabled());
    assert!(manager.worker(None).unwrap().events().is_enabled());
    assert!(config().events(true).events_enabled().unwrap());
}
