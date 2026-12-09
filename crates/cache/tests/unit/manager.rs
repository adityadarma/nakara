// Compiled as a child module to retain access to crate-private details.
use std::time::Duration;

use super::*;
use crate::{FileStoreConfig, get_json, set_json};

#[tokio::test]
async fn builds_every_store_and_custom_kinds_from_factories() {
    let config = CacheConfig::new("fast")
        .store("fast", CacheStoreConfig::Memory)
        .store("mc", CacheStoreConfig::Custom("memcached".into()));
    let error = CacheManager::builder(config.clone())
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(
        error.contains("no store registered for kind `memcached`"),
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
    let manager = CacheManager::builder(config)
        .extend("memcached", |ctx| {
            assert_eq!(ctx.name(), "mc");
            assert_eq!(ctx.app_config::<ExtensionConfig>()?.0, "typed");
            Ok(Arc::new(MemoryCache::default()) as Arc<dyn Cache>)
        })
        .build(&container)
        .unwrap();
    assert_eq!(manager.default_name(), "fast");
    assert_eq!(manager.kind("fast"), Some("array"));
    assert_eq!(manager.kind("mc"), Some("memcached"));
    assert_eq!(manager.kind("none"), None);
    let cache = manager.default_store();
    set_json(cache.as_ref(), "a", &1, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(get_json::<i32>(cache.as_ref(), "a").await.unwrap(), Some(1));
    assert!(manager.store("mc").is_ok());
    assert!(matches!(
        manager.store("none"),
        Err(NamedResourceError::NotDefined { .. })
    ));
    assert!(manager.get("none").is_none());

    let base = CacheConfig::new("m").store("m", CacheStoreConfig::Memory);
    let error = |builder: CacheManagerBuilder| builder.build(&Container::new()).err().unwrap();
    assert!(
        error(CacheManager::builder(base.clone()).extend("file", |_| unreachable!()))
            .contains("built in")
    );
    assert!(
        error(
            CacheManager::builder(base)
                .extend("x", |_| unreachable!())
                .extend("x", |_| unreachable!())
        )
        .contains("registered twice")
    );
    let _ = FileStoreConfig::new();
}

#[cfg(not(feature = "redis"))]
#[test]
fn redis_kind_needs_a_factory_without_the_feature() {
    let config = CacheConfig::new("redis").store("redis", crate::RedisStoreConfig::new());
    let error = CacheManager::builder(config)
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(
        error.contains("no store registered for kind `redis`"),
        "{error}"
    );
}
