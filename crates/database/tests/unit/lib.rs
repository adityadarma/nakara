// Compiled as a child module to retain access to crate-private details.
use super::*;
use nakara_core::Configuration;

fn parts(driver: DatabaseDriver) -> ConnectionConfig {
    ConnectionConfig::new(driver)
        .username("user")
        .database("app")
}

fn sqlite() -> ConnectionConfig {
    ConnectionConfig::new(DatabaseDriver::Sqlite)
}

#[test]
fn builds_urls_from_separate_fields() {
    let pg = ConnectionConfig::new(DatabaseDriver::Postgres)
        .host("db.example")
        .port(5433)
        .username("a@b")
        .password("p@ss:/?#")
        .database("my db");
    let parsed = Url::parse(&pg.connection_url().unwrap()).unwrap();
    assert_eq!(parsed.scheme(), "postgres");
    assert_eq!(parsed.host_str(), Some("db.example"));
    assert_eq!(parsed.port(), Some(5433));
    assert_eq!(parsed.username(), "a%40b");
    assert_eq!(parsed.password(), Some("p%40ss%3A%2F%3F%23"));
    assert_eq!(parsed.path(), "/my%20db");
    assert!(!format!("{pg:?}").contains("p@ss"));

    assert!(
        parts(DatabaseDriver::Mysql)
            .connection_url()
            .unwrap()
            .starts_with("mysql://user@127.0.0.1:3306/app")
    );
    assert!(
        parts(DatabaseDriver::Mariadb)
            .connection_url()
            .unwrap()
            .starts_with("mariadb://user@127.0.0.1:3306/app")
    );
    assert_eq!(
        sqlite().connection_url().unwrap(),
        "sqlite://app.db?mode=rwc"
    );
    assert_eq!(
        sqlite().database("data.sqlite").connection_url().unwrap(),
        "sqlite://data.sqlite?mode=rwc"
    );
    assert_eq!(
        sqlite().pool_settings().map(|pool| pool.max_connections),
        Ok(10)
    );
    // Env readers for unset variables leave every field unset.
    let missing = "NAKARA_DATABASE_TEST_SURELY_UNSET_VARIABLE";
    let from_env = sqlite()
        .url(nakara_core::env::string(missing))
        .port(nakara_core::env::parse(missing))
        .password(nakara_core::env::string(missing));
    assert_eq!(from_env, sqlite());
}

#[test]
fn rejects_ambiguous_and_invalid_connections_without_leaking_secret() {
    let mixed = ConnectionConfig::new(DatabaseDriver::Postgres)
        .url("postgres://user:supersecret@host/app")
        .password("othersecret");
    let error = mixed.connection_url().unwrap_err();
    assert!(!error.contains("supersecret") && !error.contains("othersecret"));
    let debug = format!("{mixed:?}");
    assert!(!debug.contains("supersecret") && !debug.contains("othersecret"));
    assert!(
        parts(DatabaseDriver::Postgres)
            .port(0)
            .connection_url()
            .is_err()
    );
    assert!(
        ConnectionConfig::new(DatabaseDriver::Postgres)
            .password("secret")
            .connection_url()
            .is_err()
    );
    assert!(sqlite().host("localhost").connection_url().is_err());
    assert!(
        ConnectionConfig::new(DatabaseDriver::Mysql)
            .url("postgres://host/app")
            .connection_url()
            .unwrap_err()
            .contains("does not match")
    );
    assert!(
        ConnectionConfig::new(DatabaseDriver::Mariadb)
            .url("mysql://host/app")
            .connection_url()
            .is_ok()
    );
    assert!(sqlite().max_connections(0).connection_url().is_err());
    let invalid: Result<Option<u16>, _> = Err(nakara_core::env::EnvError::invalid(
        "DB_PORT",
        "is invalid: bad digit",
    ));
    assert_eq!(
        parts(DatabaseDriver::Postgres)
            .port(invalid)
            .connection_url(),
        Err("DB_PORT is invalid: bad digit".into())
    );
}

#[test]
fn resolves_pool_settings_with_defaults_and_validates_them() {
    let defaults = sqlite().pool_settings().unwrap();
    assert_eq!(
        (
            defaults.max_connections,
            defaults.min_connections,
            defaults.acquire_timeout,
            defaults.idle_timeout,
            defaults.max_lifetime,
        ),
        (
            10,
            0,
            Duration::from_secs(30),
            Some(Duration::from_secs(600)),
            Some(Duration::from_secs(1800)),
        )
    );
    let custom = sqlite()
        .max_connections(8)
        .min_connections(2)
        .acquire_timeout(5)
        .idle_timeout(0)
        .max_lifetime(60)
        .pool_settings()
        .unwrap();
    assert_eq!(custom.min_connections, 2);
    assert_eq!(custom.acquire_timeout, Duration::from_secs(5));
    assert_eq!(custom.idle_timeout, None);
    assert_eq!(custom.max_lifetime, Some(Duration::from_secs(60)));
    assert!(sqlite().min_connections(11).connection_url().is_err());
    assert!(sqlite().acquire_timeout(0).connection_url().is_err());
    let invalid: Result<Option<u64>, _> = Err(nakara_core::env::EnvError::invalid(
        "DB_IDLE_TIMEOUT",
        "is invalid: bad digit",
    ));
    assert_eq!(
        sqlite().idle_timeout(invalid).connection_url(),
        Err("DB_IDLE_TIMEOUT is invalid: bad digit".into())
    );
}

#[test]
fn ssl_mode_uses_each_driver_parameter() {
    let query = |config: ConnectionConfig| {
        Url::parse(&config.connection_url().unwrap())
            .unwrap()
            .query()
            .map(str::to_owned)
    };
    assert_eq!(
        query(parts(DatabaseDriver::Postgres).ssl_mode(SslMode::VerifyFull)),
        Some("sslmode=verify-full".into())
    );
    assert_eq!(
        query(parts(DatabaseDriver::Mysql).ssl_mode(SslMode::Require)),
        Some("ssl-mode=required".into())
    );
    assert_eq!(
        query(parts(DatabaseDriver::Mariadb).ssl_mode(SslMode::VerifyFull)),
        Some("ssl-mode=verify_identity".into())
    );
    assert_eq!(query(parts(DatabaseDriver::Postgres)), None);
    assert!(
        sqlite()
            .ssl_mode(SslMode::Require)
            .connection_url()
            .is_err()
    );
    assert!(
        ConnectionConfig::new(DatabaseDriver::Postgres)
            .url("postgres://user@host/app")
            .ssl_mode(SslMode::Require)
            .connection_url()
            .unwrap_err()
            .contains("ssl_mode")
    );
    assert_eq!("Verify-CA".parse::<SslMode>(), Ok(SslMode::VerifyCa));
    assert!("verify_ca".parse::<SslMode>().is_err());
}

#[test]
fn default_must_be_defined_and_valid_others_may_be_incomplete() {
    let config = DatabaseConfig::fallback().unwrap();
    assert!(config.validate().is_ok());
    assert_eq!(config.default_connection().unwrap().0, "sqlite");
    let missing = "NAKARA_DATABASE_TEST_SURELY_UNSET_VARIABLE";
    assert_eq!(
        DatabaseConfig::new(nakara_core::env::string(missing))
            .validate()
            .unwrap_err(),
        "default is required"
    );
    assert!(
        DatabaseConfig::new("pgsql")
            .connection("sqlite", sqlite())
            .validate()
            .unwrap_err()
            .contains("default connection `pgsql` is not defined")
    );
    // `pgsql` lacks its username, but it is not the default.
    let incomplete = ConnectionConfig::new(DatabaseDriver::Postgres);
    let config = DatabaseConfig::new("sqlite")
        .connection("sqlite", sqlite())
        .connection("pgsql", incomplete.clone());
    assert!(config.validate().is_ok());
    let mut as_default = config.clone();
    as_default.default = "pgsql".into();
    assert!(
        as_default
            .validate()
            .unwrap_err()
            .starts_with("connection `pgsql`: username is required")
    );
    assert!(
        DatabaseConfig::new("sqlite")
            .connection("sqlite", sqlite())
            .connection("Bad-Name", sqlite())
            .validate()
            .unwrap_err()
            .contains("connection name")
    );
}

#[tokio::test]
async fn opens_default_now_and_named_pools_are_selectable() {
    let memory = || sqlite().url("sqlite::memory:");
    let config = DatabaseConfig::new("main")
        .connection("main", memory())
        .connection("reports", memory())
        .connection("pgsql", ConnectionConfig::new(DatabaseDriver::Postgres));
    let pools = open_pools(&config).await.unwrap();
    assert_eq!(pools.default_name(), "main");
    assert_eq!(pools.names().collect::<Vec<_>>(), ["main", "reports"]);
    assert!(
        pools
            .unavailable_reason("pgsql")
            .unwrap()
            .contains("username")
    );
    assert!(pools.get("reports").unwrap().ping().await.is_ok());
    assert!(Database::named(&pools, "reports").is_some());
    assert!(pools.get("nope").is_none());

    // The default is opened now: a wrong setting fails at startup.
    let broken = DatabaseConfig::new("main").connection(
        "main",
        sqlite().database("/nakara-surely-missing-directory/app.db"),
    );
    assert!(open_pools(&broken).await.is_err());
}

#[tokio::test]
async fn database_module_binds_default_and_named_connections() {
    use nakara_core::{Application, ExecutionMode, Lifecycle, Provider};

    let app = Application::builder()
        .config(|| {
            Ok::<_, String>(
                DatabaseConfig::new("main")
                    .connection(
                        "main",
                        ConnectionConfig::new(DatabaseDriver::Sqlite).url("sqlite::memory:"),
                    )
                    .connection(
                        "reporting",
                        ConnectionConfig::new(DatabaseDriver::Sqlite).url("sqlite::memory:"),
                    ),
            )
        })
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(DatabaseProvider::new()) as Box<dyn Provider>],
    )
    .await
    .unwrap();
    let pools = lifecycle.container().get::<Pools>().unwrap();
    assert_eq!(pools.default_name(), "main");
    assert!(pools.get("reporting").is_some());
    assert!(Database::named(&pools, "reporting").is_some());
    assert!(lifecycle.container().get::<Database>().is_some());
    lifecycle.shutdown();
}

#[tokio::test]
async fn database_module_preserves_an_injected_database() {
    use nakara_core::{Application, ExecutionMode, Lifecycle, Provider};

    let injected = Database::new(
        connect_pool(&ConnectionConfig::new(DatabaseDriver::Sqlite).url("sqlite::memory:"))
            .await
            .unwrap(),
    );
    let app = Application::builder().build().await.unwrap();
    let mut container = Container::new();
    container.bind(injected);
    let lifecycle = Lifecycle::start(
        ExecutionMode::Http,
        app.configs().clone(),
        container,
        vec![Box::new(DatabaseProvider::new()) as Box<dyn Provider>],
    )
    .await
    .unwrap();
    assert!(lifecycle.container().get::<Database>().is_some());
    lifecycle.shutdown();
}

#[test]
fn supported_urls_parse_to_expected_drivers() {
    for (url, driver) in [
        ("sqlite://app.db?mode=rwc", DatabaseDriver::Sqlite),
        ("postgres://user:pass@host/app", DatabaseDriver::Postgres),
        ("mysql://user:pass@host/app", DatabaseDriver::Mysql),
        ("mariadb://user:pass@host/app", DatabaseDriver::Mariadb),
    ] {
        assert_eq!(DatabaseDriver::from_url(url).unwrap(), driver);
    }
    let error = DatabaseDriver::from_url("redis://user:secret@localhost").unwrap_err();
    assert!(!error.contains("secret"));
    assert_eq!("postgresql".parse(), Ok(DatabaseDriver::Postgres));
    assert!("oracle".parse::<DatabaseDriver>().is_err());
}
