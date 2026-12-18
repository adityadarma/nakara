// Tests are compiled as a child module so they retain crate-private access.
use nakara_core::{Configuration, env};

use super::*;

fn valid() -> AuthConfig {
    AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", TokenDriverConfig::new())
        .guard("api", "token", "users")
}

fn error(config: AuthConfig) -> String {
    config.validate().unwrap_err()
}

#[test]
fn guard_and_drivers_must_reference_defined_keys() {
    assert!(valid().validate().is_ok());
    assert!(AuthConfig::fallback().is_none());
    // Drivers no guard uses are still allowed.
    assert!(
        valid()
            .driver("basic", BasicDriverConfig::new())
            .validate()
            .is_ok()
    );

    assert!(error(AuthConfig::new("api")).contains("default guard `api` is not defined in guards"));
    assert!(
        error(valid().guard("web", "session", "users")).contains("driver `session` is not defined")
    );
    let mut config = valid();
    config.guard = "web".into();
    assert!(error(config).contains("default guard `web`"));
    let missing = "NAKARA_AUTH_TEST_SURELY_UNSET_VARIABLE";
    assert_eq!(
        error(AuthConfig::new(env::string(missing)).driver("token", TokenDriverConfig::new())),
        "guard is required"
    );
    assert!(error(valid().guard("Bad-Name", "token", "users")).contains("guard name"));
    assert!(error(valid().driver("Bad-Name", TokenDriverConfig::new())).contains("driver name"));
}

#[test]
fn guard_names_fit_the_sixteen_character_guard_column() {
    let longest = "a".repeat(16);
    assert!(
        valid()
            .guard(longest.as_str(), "token", "users")
            .validate()
            .is_ok()
    );
    let too_long = "a".repeat(17);
    assert!(error(valid().guard(too_long.as_str(), "token", "users")).contains("guard name"));
    assert!(error(valid().guard("", "token", "users")).contains("guard name"));
}

#[test]
fn unset_driver_settings_use_framework_defaults() {
    let token = TokenDriverConfig::new().resolve().unwrap();
    assert_eq!(token.expiry, TokenExpiry::After(2592000));
    assert_eq!(token.prefix, "nkt_");
    assert_eq!(BasicDriverConfig::new().resolve().unwrap().realm, "app");
    assert_eq!(
        TokenDriverConfig::new()
            .ttl_seconds(60)
            .resolve()
            .unwrap()
            .expiry,
        TokenExpiry::After(60)
    );
    let custom = TokenDriverConfig::new()
        .prefix("")
        .never_expires()
        .resolve()
        .unwrap();
    assert_eq!(
        (custom.prefix.as_str(), custom.expiry),
        ("", TokenExpiry::Never)
    );
    assert!(
        error(valid().driver("token", TokenDriverConfig::new().prefix("Bad-Prefix")))
            .contains("prefix")
    );
}

#[test]
fn validates_driver_settings_and_redacts_secrets() {
    assert!(
        error(valid().driver("token", TokenDriverConfig::new().ttl_seconds(0)))
            .contains("ttl_seconds")
    );
    // Session guards share the application's session, so several may coexist.
    assert!(
        valid()
            .driver("session", SessionDriverConfig::new())
            .guard("web", "session", "users")
            .guard("admin", "session", "users")
            .validate()
            .is_ok()
    );
    assert!(
        error(valid().driver("basic", BasicDriverConfig::new().realm("a\"b"))).contains("realm")
    );
    assert!(
        error(valid().driver("ldap", DriverConfig::Custom("token".into()))).contains("custom kind")
    );
    assert!(
        valid()
            .driver("ldap", DriverConfig::Custom("ldap".into()))
            .validate()
            .is_ok()
    );
    let invalid: Result<Option<u64>, _> = Err(env::EnvError::invalid(
        "AUTH_TOKEN_TTL",
        "is invalid: bad digit",
    ));
    assert_eq!(
        error(valid().driver("token", TokenDriverConfig::new().ttl_seconds(invalid))),
        "driver `token`: AUTH_TOKEN_TTL is invalid: bad digit"
    );
}

#[test]
fn remember_seconds_defaults_to_thirty_days_and_must_be_positive() {
    assert_eq!(
        SessionDriverConfig::new().resolve(),
        Ok(SessionDriverConfig::DEFAULT_REMEMBER_SECONDS)
    );
    assert_eq!(
        SessionDriverConfig::new()
            .remember_seconds(60_u64)
            .resolve(),
        Ok(60)
    );
    assert!(
        SessionDriverConfig::new()
            .remember_seconds(0_u64)
            .resolve()
            .is_err()
    );
}
