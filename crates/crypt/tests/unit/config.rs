// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn validates_key_ids_without_storing_application_secrets() {
    let config = CryptConfig::new().primary("main");
    assert!(config.validate().is_ok());
    assert_eq!(config.primary_id(), Ok("main"));
    assert!(CryptConfig::new().primary("invalid-id").validate().is_err());
    let app_key = nakara_core::ApplicationKey::new("a".repeat(32));
    assert!(app_key.validate().is_ok());
}
