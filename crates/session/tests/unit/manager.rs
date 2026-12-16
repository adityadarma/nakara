// Compiled as a child module to retain access to crate-private details.
use nakara_http::contract::HeaderValue;

use super::*;
use crate::CookieDriverConfig;

fn memory() -> SessionDriverConfig {
    SessionDriverConfig::Memory
}

fn cookie() -> SessionDriverConfig {
    CookieDriverConfig::new().key("k".repeat(32)).into()
}

/// A manager whose driver in use is `driver`.
fn manager(driver: SessionDriverConfig) -> SessionManager {
    let name = driver.kind().to_owned();
    SessionManager::builder(
        SessionConfig::new(name.as_str())
            .driver(name, driver)
            .secure(false),
    )
    .build(&Container::new())
    .unwrap()
}

/// The cookie value of a `Set-Cookie` header.
fn value(set_cookie: &str) -> &str {
    set_cookie
        .split(';')
        .next()
        .unwrap()
        .split_once('=')
        .unwrap()
        .1
}

#[tokio::test]
async fn untouched_sessions_cost_nothing() {
    for manager in [manager(memory()), manager(cookie())] {
        let session = manager.load(None).await.unwrap();
        assert!(!session.is_loaded());
        assert_eq!(manager.save(&session).await.unwrap(), None);
        // A stale cookie is cleared.
        let stale = manager.load(Some("nonsense")).await.unwrap();
        assert!(!stale.is_loaded());
        let cleared = manager.save(&stale).await.unwrap().unwrap();
        assert!(cleared.starts_with("nakara_session=;") && cleared.contains("Max-Age=0"));
    }
}

#[tokio::test]
async fn store_driver_round_trip_regenerate_and_empty() {
    let manager = manager(memory());
    let session = manager.load(None).await.unwrap();
    session.put("user", 1).unwrap();
    let cookie = manager.save(&session).await.unwrap().unwrap();
    assert!(cookie.contains("Max-Age=7200; HttpOnly; SameSite=Lax"));
    assert!(!cookie.contains("Secure"));
    let id = value(&cookie).to_owned();
    assert_eq!(id, session.id());

    let again = manager.load(Some(&id)).await.unwrap();
    assert!(again.is_loaded());
    assert_eq!(again.get::<i64>("user"), Some(1));
    assert_eq!(
        manager.save(&again).await.unwrap(),
        None,
        "unchanged and fresh: nothing to write"
    );

    again.regenerate();
    let renewed = manager.save(&again).await.unwrap().unwrap();
    let new_id = value(&renewed).to_owned();
    assert_ne!(new_id, id);
    assert!(
        !manager.load(Some(&id)).await.unwrap().is_loaded(),
        "old id destroyed"
    );
    let current = manager.load(Some(&new_id)).await.unwrap();
    assert_eq!(current.get::<i64>("user"), Some(1));

    current.clear();
    let cleared = manager.save(&current).await.unwrap().unwrap();
    assert!(cleared.contains("Max-Age=0"));
    assert!(!manager.load(Some(&new_id)).await.unwrap().is_loaded());
}

#[tokio::test]
async fn sessions_past_half_their_lifetime_are_refreshed() {
    let store = Arc::new(MemoryStore::new());
    let manager = SessionManager::with_store(
        &SessionConfig::new("x").lifetime_seconds(100),
        store.clone(),
    )
    .unwrap();
    let session = manager.load(None).await.unwrap();
    session.put("a", 1).unwrap();
    let id = value(&manager.save(&session).await.unwrap().unwrap()).to_owned();
    let key = digest(&id);
    store
        .write(&key, r#"{"data":{"a":1}}"#, now() + 40)
        .await
        .unwrap();
    let session = manager.load(Some(&id)).await.unwrap();
    assert!(manager.save(&session).await.unwrap().is_some());
    assert!(store.read(&key).await.unwrap().unwrap().expires_at > now() + 90);
}

#[tokio::test]
async fn cookie_driver_round_trip_keeps_nothing_on_the_server() {
    let manager = manager(cookie());
    let session = manager.load(None).await.unwrap();
    session.put("user", 1).unwrap();
    let sealed = value(&manager.save(&session).await.unwrap().unwrap()).to_owned();
    assert!(sealed.starts_with("v1."));
    let loaded = manager.load(Some(&sealed)).await.unwrap();
    assert!(loaded.is_loaded());
    assert_eq!(loaded.get::<i64>("user"), Some(1));
    assert!(!manager.load(Some("v1.forged")).await.unwrap().is_loaded());

    let big = manager.load(None).await.unwrap();
    big.put("blob", "x".repeat(4000)).unwrap();
    assert!(manager.save(&big).await.is_err(), "too big for a cookie");
}

#[test]
fn reads_the_cookie_among_others_and_writes_attributes() {
    let manager = SessionManager::builder(
        SessionConfig::new("local")
            .driver("local", memory())
            .cookie("app_session")
            .domain("example.com")
            .path("/app")
            .same_site(crate::SameSite::Strict),
    )
    .build(&Container::new())
    .unwrap();
    let mut headers = HeaderMap::new();
    headers.append(
        header::COOKIE,
        HeaderValue::from_static("a=1; app_session_x=2"),
    );
    headers.append(
        header::COOKIE,
        HeaderValue::from_static("app_session=abc; b=3"),
    );
    assert_eq!(manager.cookie_value(&headers), Some("abc"));
    assert_eq!(
        manager.set_cookie("v", 60),
        "app_session=v; Path=/app; Max-Age=60; HttpOnly; SameSite=Strict; Domain=example.com; Secure"
    );
    assert_eq!(manager.driver(), "local");
}

#[tokio::test]
async fn custom_kinds_come_from_registered_factories() {
    let config = SessionConfig::new("dynamo")
        .driver("dynamo", SessionDriverConfig::Custom("dynamodb".into()))
        .driver("file", crate::FileDriverConfig::new());
    let error = SessionManager::builder(config.clone())
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(
        error.contains("no store registered for kind `dynamodb`"),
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
    container.bind(app).bind(Arc::new(MemoryStore::new()));
    let manager = SessionManager::builder(config)
        .extend("memcached", |_| {
            unreachable!("unused kinds are never built")
        })
        .extend("dynamodb", |ctx| {
            assert_eq!(ctx.name(), "dynamo");
            assert_eq!(ctx.config().kind(), "dynamodb");
            assert_eq!(ctx.app_config::<ExtensionConfig>()?.0, "typed");
            let store = ctx.container().get::<Arc<MemoryStore>>().unwrap();
            Ok((*store).clone() as Arc<dyn SessionStore>)
        })
        .build(&container)
        .unwrap();
    assert_eq!(manager.driver(), "dynamo");
    let session = manager.load(None).await.unwrap();
    session.put("a", 1).unwrap();
    assert!(manager.save(&session).await.unwrap().is_some());

    let error = |builder: SessionManagerBuilder| builder.build(&Container::new()).err().unwrap();
    let memory_config = SessionConfig::new("array").driver("array", memory());
    assert!(
        error(SessionManager::builder(memory_config.clone()).extend("file", |_| unreachable!()))
            .contains("built in")
    );
    assert!(
        error(
            SessionManager::builder(memory_config)
                .extend("memcached", |_| unreachable!())
                .extend("memcached", |_| unreachable!())
        )
        .contains("registered twice")
    );
}

/// Without a `SessionDatabaseService`, the `database` kind explains what to bind.
#[test]
fn database_kind_needs_a_session_database() {
    let config =
        SessionConfig::new("database").driver("database", crate::DatabaseDriverConfig::new());
    let error = SessionManager::builder(config)
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(error.contains("SessionDatabaseService"), "{error}");
}

fn short_lived() -> SessionConfig {
    SessionConfig::new("x")
        .lifetime_seconds(100)
        .absolute_lifetime_seconds(1000)
}

#[tokio::test]
async fn a_session_past_its_absolute_lifetime_is_destroyed_however_active_it_is() {
    for kind in ["store", "cookie"] {
        let store = Arc::new(MemoryStore::new());
        let manager = if kind == "store" {
            SessionManager::with_store(&short_lived(), store.clone()).unwrap()
        } else {
            self::manager(cookie())
        };
        let session = manager.load(None).await.unwrap();
        session.put("a", 1).unwrap();
        let cookie_value = value(&manager.save(&session).await.unwrap().unwrap()).to_owned();

        // Age the session: created 2000 seconds ago, still idle-fresh.
        let aged = manager.load(Some(&cookie_value)).await.unwrap();
        aged.state().payload.created_at = Some(now() - 2000);
        aged.state().dirty = true;
        let aged_value = value(&manager.save(&aged).await.unwrap().unwrap()).to_owned();
        let limit = if kind == "store" { 1000 } else { 7 * 24 * 3600 };
        if kind == "cookie" {
            // The default absolute lifetime is 7 days; age past it.
            let again = manager.load(Some(&aged_value)).await.unwrap();
            again.state().payload.created_at = Some(now() - limit - 1);
            again.state().dirty = true;
            let stale = value(&manager.save(&again).await.unwrap().unwrap()).to_owned();
            let expired = manager.load(Some(&stale)).await.unwrap();
            assert!(!expired.is_loaded(), "{kind}: past the absolute lifetime");
        } else {
            let expired = manager.load(Some(&aged_value)).await.unwrap();
            assert!(!expired.is_loaded(), "{kind}: past the absolute lifetime");
            let cleared = manager.save(&expired).await.unwrap().unwrap();
            assert!(cleared.contains("Max-Age=0"), "cookie cleared: {cleared}");
            assert!(
                store.read(&digest(&aged_value)).await.unwrap().is_none(),
                "expired session removed from the store"
            );
        }
    }
}

#[tokio::test]
async fn the_stored_expiry_never_passes_the_absolute_lifetime() {
    let store = Arc::new(MemoryStore::new());
    let manager = SessionManager::with_store(&short_lived(), store.clone()).unwrap();
    let session = manager.load(None).await.unwrap();
    session.put("a", 1).unwrap();
    session.state().payload.created_at = Some(now() - 950);
    let cookie = manager.save(&session).await.unwrap().unwrap();
    let id = value(&cookie).to_owned();
    let expires = store.read(&digest(&id)).await.unwrap().unwrap().expires_at;
    assert!(
        (expires - (now() + 50)).abs() <= 2,
        "capped at created_at + 1000, not now + 100: {}",
        expires - now()
    );
    assert!(
        cookie.contains("Max-Age=49") || cookie.contains("Max-Age=50"),
        "{cookie}"
    );
}

#[tokio::test]
async fn restart_lifetime_gives_a_login_a_fresh_absolute_lifetime() {
    let store = Arc::new(MemoryStore::new());
    let manager = SessionManager::with_store(&short_lived(), store.clone()).unwrap();
    let guest = manager.load(None).await.unwrap();
    guest.put("a", 1).unwrap();
    guest.state().payload.created_at = Some(now() - 900);
    let id = value(&manager.save(&guest).await.unwrap().unwrap()).to_owned();

    let session = manager.load(Some(&id)).await.unwrap();
    session.regenerate();
    assert_eq!(
        session.state().payload.created_at,
        Some(now() - 900),
        "regenerate does not extend the lifetime"
    );
    session.restart_lifetime();
    let id = value(&manager.save(&session).await.unwrap().unwrap()).to_owned();
    let expires = store.read(&digest(&id)).await.unwrap().unwrap().expires_at;
    assert!((expires - (now() + 100)).abs() <= 2);
    let loaded = manager.load(Some(&id)).await.unwrap();
    assert!(loaded.is_loaded());
}
