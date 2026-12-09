// Compiled as a child module to retain access to crate-private details.
use crate::{ApplicationKey, Configuration, Setting};

#[test]
fn application_key_requires_a_long_secret_and_never_prints_it() {
    let key = ApplicationKey::new("a".repeat(32));
    assert!(key.validate().is_ok());
    assert!(!format!("{key:?}").contains(&"a".repeat(32)));
    assert!(ApplicationKey::new("short").validate().is_err());
    assert!(
        ApplicationKey::new(Setting::<String>::Unset)
            .validate()
            .is_err()
    );
}

#[cfg(feature = "logging")]
#[tokio::test]
async fn invalid_logging_config_fails_during_bootstrap() {
    let error = crate::Application::builder()
        .name("logging-test")
        .config(|| {
            Ok::<_, String>(nakara_logging::LoggingConfig {
                filter: "[".into(),
                json: false,
            })
        })
        .build()
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("logging"), "{error}");
}
