// Compiled as a child module to retain access to crate-private details.
use nakara_core::{Configuration, env};

use super::*;

fn error(config: SessionConfig) -> String {
    config.validate().unwrap_err()
}

fn memory() -> SessionConfig {
    SessionConfig::new("array").driver("array", SessionDriverConfig::Memory)
}

#[test]
fn unset_values_use_framework_defaults() {
    let missing = "NAKARA_SESSION_TEST_SURELY_UNSET_VARIABLE";
    let from_env = memory()
        .lifetime_seconds(env::parse(missing))
        .secure(env::parse(missing))
        .same_site(env::parse(missing))
        .cookie(env::string(missing))
        .domain(env::string(missing));
    assert_eq!(from_env, memory());
    let config = from_env.resolve().unwrap();
    assert_eq!(config.lifetime_seconds, 7200);
    assert_eq!(config.absolute_lifetime_seconds, 7 * 24 * 3600);
    assert_eq!(config.cookie, "__Host-nakara_session");
    assert!(config.secure);
    assert_eq!(config.same_site, SameSite::Lax);
    assert_eq!(config.path, "/");
    assert_eq!(config.domain, None);
    assert_eq!(
        DatabaseDriverConfig::new()
            .table(env::string(missing))
            .table_name(),
        Ok("sessions".into())
    );
    assert_eq!(
        FileDriverConfig::new().directory(),
        Ok(PathBuf::from("storage/sessions"))
    );
    assert_eq!(FileDriverConfig::new().fsync_enabled(), Ok(true));
    assert_eq!(
        FileDriverConfig::new().fsync(false).fsync_enabled(),
        Ok(false)
    );
    assert_eq!(
        FileDriverConfig::new()
            .fsync(env::parse(missing))
            .fsync_enabled(),
        Ok(true)
    );
    assert!(SessionConfig::fallback().is_none());
}

#[test]
fn driver_must_be_defined_and_each_driver_checks_its_own_settings() {
    assert!(memory().validate().is_ok());
    assert_eq!(
        error(SessionConfig::new(env::string(
            "NAKARA_SESSION_TEST_SURELY_UNSET_VARIABLE"
        ))),
        "driver is required"
    );
    assert!(error(SessionConfig::new("redis")).contains("driver `redis` is not defined"));
    assert!(
        error(memory().driver("Bad-Name", SessionDriverConfig::Memory)).contains("driver name")
    );
    assert!(
        error(memory().driver(
            "database",
            DatabaseDriverConfig::new().table("sessions; DROP")
        ))
        .contains("driver `database`: table")
    );
    assert!(
        error(memory().driver("file", FileDriverConfig::new().path(" ")))
            .contains("driver `file`: path")
    );
    assert!(
        error(memory().driver("cookie", CookieDriverConfig::new().key("short")))
            .contains("32 bytes")
    );
    assert!(
        error(memory().driver("x", SessionDriverConfig::Custom("file".into())))
            .contains("custom kind")
    );
    assert!(
        memory()
            .driver("memcached", SessionDriverConfig::Custom("memcached".into()))
            .validate()
            .is_ok()
    );
}

#[test]
fn legacy_cookie_key_is_checked_only_when_configured() {
    let unset =
        CookieDriverConfig::new().key(env::string("NAKARA_SESSION_TEST_SURELY_UNSET_VARIABLE"));
    assert!(memory().driver("cookie", unset.clone()).validate().is_ok());
    let mut config = memory().driver("cookie", unset);
    config.driver = "cookie".into();
    // APP_KEY is resolved by SessionProvider when the cookie driver starts.
    assert!(config.validate().is_ok());

    let set = SessionConfig::new("cookie")
        .driver("cookie", CookieDriverConfig::new().key("k".repeat(32)));
    assert!(set.validate().is_ok());
    assert!(!format!("{set:?}").contains(&"k".repeat(32)));
}

#[test]
fn rejects_invalid_cookie_settings() {
    assert!(error(memory().lifetime_seconds(0)).contains("lifetime_seconds"));
    assert!(error(memory().cookie("a b")).contains("cookie"));
    assert!(error(memory().same_site(SameSite::None).secure(false)).contains("requires secure"));
    assert!(memory().same_site(SameSite::None).validate().is_ok());
    assert!(error(memory().path("app")).contains("path"));
    assert!(error(memory().domain("a;b")).contains("domain"));
    let invalid: Result<Option<SameSite>, _> = Err(env::EnvError::invalid(
        "SESSION_SAME_SITE",
        "is invalid: must be lax, strict, or none",
    ));
    assert_eq!(
        error(memory().same_site(invalid)),
        "SESSION_SAME_SITE is invalid: must be lax, strict, or none"
    );
    assert_eq!("STRICT".parse(), Ok(SameSite::Strict));
    assert!("sometimes".parse::<SameSite>().is_err());
}

#[test]
fn cookie_name_gets_the_host_prefix_only_when_the_browser_would_accept_it() {
    let name = |config: SessionConfig| config.resolve().unwrap().cookie;
    assert_eq!(name(memory()), "__Host-nakara_session");
    assert_eq!(name(memory().secure(false)), "nakara_session");
    assert_eq!(name(memory().domain("example.com")), "nakara_session");
    assert_eq!(name(memory().path("/app")), "nakara_session");
    assert_eq!(name(memory().cookie("custom")), "custom");

    assert!(error(memory().cookie("__Host-x").secure(false)).contains("__Host-"));
    assert!(error(memory().cookie("__Host-x").path("/app")).contains("__Host-"));
    assert!(error(memory().cookie("__Host-x").domain("example.com")).contains("__Host-"));
    assert!(memory().cookie("__Host-x").validate().is_ok());
}

#[test]
fn absolute_lifetime_must_exceed_the_idle_lifetime() {
    let config = memory().lifetime_seconds(3600);
    assert!(error(config.clone().absolute_lifetime_seconds(3600)).contains("greater than"));
    assert!(error(config.clone().absolute_lifetime_seconds(60)).contains("greater than"));
    assert!(error(config.clone().absolute_lifetime_seconds(401 * 24 * 3600)).contains("400 days"));
    assert!(config.absolute_lifetime_seconds(3601).validate().is_ok());
    assert!(
        error(memory().lifetime_seconds(8 * 24 * 3600)).contains("greater than"),
        "an idle lifetime above the 7 day default needs a larger absolute lifetime"
    );
}
