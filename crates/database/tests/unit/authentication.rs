use super::*;

fn config(providers: &[(&str, ProviderConfig)]) -> AuthConfig {
    providers
        .iter()
        .fold(AuthConfig::new("api"), |config, (name, provider)| {
            config.provider(*name, provider.clone())
        })
}

fn database() -> ProviderConfig {
    DatabaseProviderConfig::new().into()
}

#[test]
fn the_only_database_provider_is_the_user_source() {
    let config = config(&[("legacy", ProviderConfig::custom()), ("users", database())]);
    assert_eq!(user_provider_name(&config, None).unwrap(), "users");
}

#[test]
fn a_config_without_a_database_provider_is_rejected() {
    let config = config(&[("legacy", ProviderConfig::custom())]);
    let message = user_provider_name(&config, None).unwrap_err();
    assert!(message.contains("no database provider"), "{message}");
    assert!(message.contains("AuthConfig::provider"), "{message}");
}

#[test]
fn several_database_providers_need_a_choice() {
    let config = config(&[("users", database()), ("admins", database())]);
    let message = user_provider_name(&config, None).unwrap_err();
    assert!(message.contains("admins, users"), "{message}");
    assert!(message.contains("user_provider"), "{message}");
    assert_eq!(
        user_provider_name(&config, Some("admins")).unwrap(),
        "admins"
    );
}
