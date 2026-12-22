// Compiled as a child module to retain access to crate-private details.
use crate::env::{self, EnvError};
use crate::{Application, ApplicationConfig, ApplicationKey, Configuration, Setting, Tz};

#[test]
fn application_key_requires_a_long_secret_and_never_prints_it() {
    let key = ApplicationKey::new("a".repeat(32));
    assert_eq!(key.secret().unwrap(), "a".repeat(32));
    assert!(!format!("{key:?}").contains(&"a".repeat(32)));
    assert!(ApplicationKey::new("short").secret().is_err());
    assert_eq!(
        ApplicationKey::new(Setting::<String>::Unset).secret(),
        Err("application key is required".to_owned())
    );
}

#[test]
fn unset_config_means_utc_and_no_key() {
    let config = ApplicationConfig::new();
    assert!(config.validate().is_ok());
    assert_eq!(config.timezone_value(), Ok(Tz::UTC));
    assert_eq!(config.timezone_name(), Ok("UTC"));
    assert_eq!(
        config.app_key().secret(),
        Err("application key is required".to_owned())
    );
}

#[test]
fn config_keeps_key_and_timezone_and_never_prints_the_key() {
    let secret = "a".repeat(32);
    let config = ApplicationConfig::new()
        .key(secret.clone())
        .timezone("Asia/Jakarta");
    assert!(config.validate().is_ok());
    assert_eq!(config.app_key().secret(), Ok(secret.as_str()));
    assert_eq!(config.timezone_value(), Ok(Tz::Asia__Jakarta));
    assert_eq!(config.timezone_name(), Ok("Asia/Jakarta"));
    assert!(!format!("{config:?}").contains(&secret));
}

#[test]
fn config_rejects_bad_values() {
    assert_eq!(
        ApplicationConfig::new().key("short").validate(),
        Err("application key must contain at least 32 bytes".to_owned())
    );
    assert_eq!(
        ApplicationConfig::new().timezone("Mars/Olympus").validate(),
        Err("timezone `Mars/Olympus` is not a valid IANA timezone".to_owned())
    );
    for name in ["", "jakarta"] {
        assert!(ApplicationConfig::new().timezone(name).validate().is_err());
    }
    let invalid = |name: &str| Setting::<String>::Invalid(EnvError::invalid(name, "is invalid"));
    assert_eq!(
        ApplicationConfig::new()
            .timezone(invalid("APP_TIMEZONE"))
            .validate(),
        Err("APP_TIMEZONE is invalid".to_owned())
    );
    assert_eq!(
        ApplicationConfig::new().key(invalid("APP_KEY")).validate(),
        Err("APP_KEY is invalid".to_owned())
    );
}

#[test]
fn env_readers_leave_unset_variables_to_the_defaults() {
    let missing = "NAKARA_APPLICATION_TEST_SURELY_UNSET_VARIABLE";
    let config = ApplicationConfig::new()
        .key(env::string(missing))
        .timezone(env::string(missing));
    assert_eq!(config, ApplicationConfig::new());
    let defaulted =
        ApplicationConfig::new().timezone(env::string(missing).default("Asia/Makassar"));
    assert_eq!(defaulted.timezone_name(), Ok("Asia/Makassar"));
}

#[tokio::test]
async fn application_loads_the_registered_config_and_falls_back_to_defaults() {
    let chosen = Application::builder()
        .config(|| Ok::<_, String>(ApplicationConfig::new().timezone("Asia/Jakarta")))
        .build()
        .await
        .unwrap();
    assert_eq!(
        chosen
            .config::<ApplicationConfig>()
            .unwrap()
            .timezone_name(),
        Ok("Asia/Jakarta")
    );

    let fallback = Application::builder().build().await.unwrap();
    assert_eq!(
        fallback
            .config::<ApplicationConfig>()
            .unwrap()
            .timezone_name(),
        Ok("UTC")
    );

    let invalid = Application::builder()
        .config(|| Ok::<_, String>(ApplicationConfig::new().timezone("Mars/Olympus")))
        .build()
        .await
        .unwrap();
    let error = invalid.config::<ApplicationConfig>().unwrap_err();
    assert!(error.to_string().contains("Mars/Olympus"), "{error}");
}

#[cfg(feature = "logging")]
#[tokio::test]
async fn invalid_logging_config_fails_during_bootstrap() {
    let error = crate::Application::builder()
        .name("logging-test")
        .config(|| {
            Ok::<_, String>(nakara_logging::LoggingConfig {
                filter: "[".into(),
                ..Default::default()
            })
        })
        .build()
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("logging"), "{error}");
}
