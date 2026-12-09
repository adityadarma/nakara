// Tests are compiled as a child module so they retain crate-private access.
use nakara_core::{Configuration, env};

use super::*;

fn config() -> CacheConfig {
    CacheConfig::new("array")
        .store("array", CacheStoreConfig::Memory)
        .store("file", FileStoreConfig::new())
        .store("redis", RedisStoreConfig::new())
}

#[test]
fn default_must_be_defined_and_each_store_checks_its_settings() {
    assert!(config().validate().is_ok());
    let missing = "NAKARA_CACHE_TEST_SURELY_UNSET_VARIABLE";
    assert_eq!(
        CacheConfig::new(env::string(missing))
            .validate()
            .unwrap_err(),
        "default is required"
    );
    assert!(
        CacheConfig::new("x")
            .validate()
            .unwrap_err()
            .contains("default store `x` is not defined")
    );
    let bad = |store: CacheStoreConfig| config().store("other", store).validate().unwrap_err();
    assert!(bad(FileStoreConfig::new().path(" ").into()).contains("store `other`: path"));
    assert!(bad(RedisStoreConfig::new().connection("Bad").into()).contains("connection"));
    assert!(bad(RedisStoreConfig::new().prefix("a b").into()).contains("prefix"));
    assert!(bad(CacheStoreConfig::Custom("redis".into())).contains("custom kind"));
    assert!(
        config()
            .store("mc", CacheStoreConfig::Custom("memcached".into()))
            .validate()
            .is_ok()
    );
    assert_eq!(
        FileStoreConfig::new()
            .path(env::string(missing))
            .directory(),
        Ok(PathBuf::from("storage/cache"))
    );
    assert_eq!(
        RedisStoreConfig::new().key_prefix(),
        Ok("nakara_cache:".into())
    );
}

#[test]
fn database_store_validates_table_and_connection() {
    use crate::DatabaseStoreConfig;
    let valid = CacheConfig::new("db").store(
        "db",
        DatabaseStoreConfig::new()
            .table("app_cache")
            .connection("audit"),
    );
    assert!(nakara_core::Configuration::validate(&valid).is_ok());
    assert_eq!(DatabaseStoreConfig::new().table_name().unwrap(), "cache");
    for table in ["1cache", "Cache", "a-b", ""] {
        let config = CacheConfig::new("db").store("db", DatabaseStoreConfig::new().table(table));
        assert!(
            nakara_core::Configuration::validate(&config).is_err(),
            "{table}"
        );
    }
    let missing = crate::CacheManager::builder(
        CacheConfig::new("db").store("db", DatabaseStoreConfig::new()),
    )
    .build(&nakara_core::Container::new())
    .err()
    .unwrap();
    assert!(missing.contains("CacheDatabaseService"), "{missing}");
}
