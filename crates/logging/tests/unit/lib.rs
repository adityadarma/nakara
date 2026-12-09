// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn default_config_uses_text_info_logging() {
    let config = LoggingConfig::default();
    assert_eq!(config.filter, "info");
    assert!(!config.json);
}

#[test]
fn invalid_filter_does_not_install_a_subscriber() {
    let config = LoggingConfig {
        filter: "[".into(),
        json: true,
    };
    assert!(init(&config).is_err());
}
