// Compiled as a child module to retain access to crate-private details.
use nakara_core::Container;

use super::*;
use crate::{RedisDriverConfig, SessionConfig, SessionManager};

fn config(connection: Option<&str>) -> SessionConfig {
    let mut driver = RedisDriverConfig::new().prefix("test_session:");
    if let Some(name) = connection {
        driver = driver.connection(name);
    }
    SessionConfig::new("redis").driver("redis", driver)
}

#[test]
fn finds_the_client_by_name_or_default() {
    let error = SessionManager::builder(config(None))
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(error.contains("RedisProvider"), "{error}");
    let client = Client::open("redis://127.0.0.1:1/0").unwrap();
    let mut container = Container::new();
    container.bind(client.clone());
    assert!(
        SessionManager::builder(config(None))
            .build(&container)
            .is_ok()
    );
    let error = SessionManager::builder(config(Some("sessions")))
        .build(&container)
        .err()
        .unwrap();
    assert!(error.contains("redis connection `sessions`"), "{error}");
    container.bind_named("sessions", client);
    assert!(
        SessionManager::builder(config(Some("sessions")))
            .build(&container)
            .is_ok()
    );
}

#[tokio::test]
async fn unreachable_server_fails_without_leaking_details() {
    let store = RedisSessionStore::new(
        Client::open("redis://:secret@127.0.0.1:1/0").unwrap(),
        "test_session:",
    );
    let error = store.read(&"a".repeat(64)).await.unwrap_err().to_string();
    assert!(error.starts_with("session: redis store:"), "{error}");
    assert!(!error.contains("secret"));
}

/// Needs a server: `NAKARA_TEST_REDIS_URL=redis://127.0.0.1:6379`.
#[tokio::test]
async fn stores_sessions_in_redis() {
    let Ok(url) = std::env::var("NAKARA_TEST_REDIS_URL") else {
        return;
    };
    let prefix = format!("test_session:{}:", uuid::Uuid::new_v4().simple());
    let store = RedisSessionStore::new(Client::open(url.as_str()).unwrap(), prefix.as_str());
    crate::driver::test_support::exercise(&store).await;

    let mut container = Container::new();
    container.bind(Client::open(url.as_str()).unwrap());
    let manager = SessionManager::builder(
        SessionConfig::new("redis")
            .driver("redis", RedisDriverConfig::new().prefix(prefix.as_str())),
    )
    .build(&container)
    .unwrap();
    let session = manager.load(None).await.unwrap();
    session.put("user", 1).unwrap();
    let cookie = manager.save(&session).await.unwrap().unwrap();
    let id = cookie.split(';').next().unwrap().split_once('=').unwrap().1;
    let loaded = manager.load(Some(id)).await.unwrap();
    assert_eq!(loaded.get::<i64>("user"), Some(1));
    let ttl: i64 = redis::cmd("TTL")
        .arg(format!("{prefix}{}", crate::session::digest(id)))
        .query_async(&mut store.connection().await.unwrap())
        .await
        .unwrap();
    assert!(ttl > 7000, "expires with the session lifetime, got {ttl}");
}
