// Compiled as a child module to retain access to crate-private details.
use nakara_core::{Configuration, env};

use super::*;

fn config() -> RedisConfig {
    RedisConfig::new("default")
        .connection("default", RedisConnectionConfig::new())
        .connection(
            "cache",
            RedisConnectionConfig::new()
                .host("cache.internal")
                .port(6380)
                .username("app")
                .password("p@ss:/word")
                .database(2),
        )
}

#[test]
fn builds_urls_and_redacts_secrets() {
    assert_eq!(
        RedisConnectionConfig::new().url_string().unwrap(),
        "redis://127.0.0.1:6379/0"
    );
    let cache = &config().connections["cache"];
    assert_eq!(
        cache.url_string().unwrap(),
        "redis://app:p%40ss%3A%2Fword@cache.internal:6380/2"
    );
    assert!(!format!("{cache:?}").contains("p@ss"));
    assert_eq!(
        RedisConnectionConfig::new()
            .password("secret")
            .url_string()
            .unwrap(),
        "redis://:secret@127.0.0.1:6379/0"
    );
    assert_eq!(
        RedisConnectionConfig::new()
            .url("rediss://host:6380/1")
            .url_string()
            .unwrap(),
        "rediss://host:6380/1"
    );
    let missing = "NAKARA_REDIS_TEST_SURELY_UNSET_VARIABLE";
    assert_eq!(
        RedisConnectionConfig::new()
            .url(env::string(missing))
            .port(env::parse(missing)),
        RedisConnectionConfig::new()
    );
}

#[test]
fn validates_names_default_and_every_connection() {
    assert!(config().validate().is_ok());
    assert!(
        RedisConfig::new("x")
            .validate()
            .unwrap_err()
            .contains("default connection `x` is not defined")
    );
    assert!(
        config()
            .connection("Bad", RedisConnectionConfig::new())
            .validate()
            .unwrap_err()
            .contains("connection name")
    );
    let bad = |connection: RedisConnectionConfig| {
        config()
            .connection("other", connection)
            .validate()
            .unwrap_err()
    };
    assert!(bad(RedisConnectionConfig::new().url("http://x")).contains("redis://"));
    assert!(bad(RedisConnectionConfig::new().url("redis://x").host("y")).contains("combined"));
    assert!(bad(RedisConnectionConfig::new().port(0)).contains("port"));
    assert!(bad(RedisConnectionConfig::new().username("u")).contains("password"));
    assert!(bad(RedisConnectionConfig::new().host("a b")).contains("host"));
    let secret = bad(RedisConnectionConfig::new()
        .url("redis://:supersecret@x")
        .password("other"));
    assert!(!secret.contains("supersecret"));
}

#[test]
fn opens_clients_without_connecting_and_binds_them_by_name() {
    let connections = open(&config()).unwrap();
    assert_eq!(connections.default_name(), "default");
    assert_eq!(
        connections.names().collect::<Vec<_>>(),
        ["cache", "default"]
    );
    let mut container = Container::new();
    connections.bind(&mut container);
    assert!(container.get::<redis::Client>().is_some());
    assert!(container.get_named::<redis::Client>("cache").is_some());
    assert!(container.get_named::<redis::Client>("missing").is_none());
    assert!(container.get::<RedisConnections>().is_some());
    let connections = container.get::<RedisConnections>().unwrap();
    assert!(matches!(
        connections.connection("missing"),
        Err(NamedResourceError::NotDefined { ref name, .. }) if name == "missing"
    ));
    assert!(connections.get("missing").is_none());
}

/// Needs a server: `NAKARA_TEST_REDIS_URL=redis://127.0.0.1:6379`.
#[tokio::test]
async fn pings_a_real_server() {
    let Ok(url) = std::env::var("NAKARA_TEST_REDIS_URL") else {
        return;
    };
    let config = RedisConfig::new("default")
        .connection("default", RedisConnectionConfig::new().url(url.as_str()))
        .connection("down", RedisConnectionConfig::new().port(1));
    let connections = open(&config).unwrap();
    connections.ping("default").await.unwrap();
    let error = connections.ping("down").await.unwrap_err();
    assert!(error.starts_with("redis connection `down`"), "{error}");
}

#[test]
fn without_a_loader_the_config_is_one_default_local_connection() {
    let config = RedisConfig::fallback().unwrap();
    config.validate().unwrap();
    assert_eq!(config.default_name().unwrap(), "default");
    let connections = open(&config).unwrap();
    assert_eq!(connections.names().collect::<Vec<_>>(), ["default"]);
    assert_eq!(
        connections
            .default_client()
            .get_connection_info()
            .addr
            .to_string(),
        "127.0.0.1:6379"
    );
}
