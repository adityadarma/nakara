// Compiled as a child module to retain access to crate-private details.
use nakara_core::{Configuration, env::EnvError};

use super::*;

#[test]
fn unset_values_use_framework_defaults() {
    let config = HashConfig::new();
    assert_eq!(HashConfig::fallback(), Some(config.clone()));
    assert!(config.validate().is_ok());
    assert_eq!(config.default_name(), Ok("argon2id"));
    assert_eq!(
        config.drivers.keys().collect::<Vec<_>>(),
        ["argon2id", "bcrypt", "scrypt"]
    );
    // An env reader for an unset variable leaves the value unset.
    let missing = "NAKARA_HASH_TEST_SURELY_UNSET_VARIABLE";
    let from_env = HashConfig::new()
        .default(nakara_core::env::string(missing))
        .driver(
            "bcrypt",
            BcryptConfig::new().cost(nakara_core::env::parse(missing)),
        );
    assert_eq!(from_env, config);
}

#[test]
fn set_values_come_from_the_config() {
    let config = HashConfig::new()
        .default("bcrypt")
        .driver("bcrypt", BcryptConfig::new().cost(12));
    assert!(config.validate().is_ok());
    assert_eq!(
        config.default_driver(),
        Ok(&HashDriverConfig::Bcrypt(BcryptConfig::new().cost(12)))
    );
    // Any name works; the variant decides the algorithm.
    let named = HashConfig::new()
        .default("strong")
        .driver("strong", BcryptConfig::new().cost(14));
    assert!(named.validate().is_ok());
    assert_eq!(named.default_driver().unwrap().kind(), "bcrypt");
}

#[test]
fn default_must_be_a_defined_driver() {
    let error = |config: HashConfig| config.validate().unwrap_err();
    assert_eq!(
        error(HashConfig::new().default("md5")),
        "default hash driver `md5` is not defined in drivers"
    );
    let mut empty = HashConfig::new();
    empty.drivers.clear();
    assert!(error(empty).contains("`argon2id` is not defined in drivers"));
    assert!(
        error(HashConfig::new().driver("Bad-Name", BcryptConfig::new())).contains("driver name")
    );
}

#[test]
fn validates_every_driver_and_reports_env_errors() {
    let error = |config: HashConfig| config.validate().unwrap_err();
    // Checked even when the driver is not the default.
    assert!(
        error(HashConfig::new().driver("bcrypt", BcryptConfig::new().cost(4)))
            .starts_with("hash driver `bcrypt`: bcrypt cost")
    );
    assert!(
        error(HashConfig::new().driver("scrypt", ScryptConfig::new().log_n(25)))
            .starts_with("hash driver `scrypt`")
    );
    let invalid = || -> Result<Option<u32>, EnvError> {
        Err(EnvError::invalid(
            "HASH_BCRYPT_COST",
            "is invalid: bad digit",
        ))
    };
    assert_eq!(
        error(HashConfig::new().driver("bcrypt", BcryptConfig::new().cost(invalid()))),
        "hash driver `bcrypt`: HASH_BCRYPT_COST is invalid: bad digit"
    );
    let driver: Result<Option<String>, _> =
        Err(EnvError::invalid("HASH_DRIVER", "must contain valid UTF-8"));
    assert_eq!(
        error(HashConfig::new().default(driver)),
        "HASH_DRIVER must contain valid UTF-8"
    );
}
