// Compiled as a child module to retain access to crate-private details.
use super::*;

#[tokio::test]
async fn from_config_selects_driver() {
    let config = HashConfig::new()
        .default("bcrypt")
        .driver("bcrypt", BcryptConfig::new().cost(10));
    let bcrypt = Hash::from_config(&config).unwrap();
    assert!(
        bcrypt
            .make("password123")
            .await
            .unwrap()
            .starts_with("$2b$")
    );
    assert!(matches!(
        Hash::from_config(&HashConfig::new().default("md5")),
        Err(HashError::Configuration(_))
    ));
    let scrypt = Hash::from_driver(&config.drivers["scrypt"]).unwrap();
    assert!(
        scrypt
            .make("password123")
            .await
            .unwrap()
            .starts_with("$scrypt$")
    );
    let default = Hash::from_config(&HashConfig::new()).unwrap();
    assert!(
        default
            .make("password123")
            .await
            .unwrap()
            .starts_with("$argon2id$")
    );
}

#[tokio::test]
async fn changing_driver_keeps_legacy_passwords_valid_until_rehash() {
    let argon = Hash::argon2id(Argon2idConfig::default()).unwrap();
    let bcrypt = Hash::bcrypt(BcryptConfig::new().cost(10)).unwrap();
    let scrypt = Hash::scrypt(ScryptConfig::new().log_n(14).r(8).p(1)).unwrap();
    let a = argon.make("password123").await.unwrap();
    let b = bcrypt.make("password123").await.unwrap();
    let s = scrypt.make("password123").await.unwrap();
    for (hasher, old_hash) in [(&argon, &b), (&argon, &s), (&bcrypt, &a), (&scrypt, &a)] {
        assert!(hasher.check("password123", old_hash).await);
        assert!(!hasher.check("wrong", old_hash).await);
        assert!(hasher.needs_rehash(old_hash));
    }
}

#[tokio::test]
async fn is_hashed_recognizes_encoded_hashes_only() {
    let argon = Hash::argon2id(Argon2idConfig::default()).unwrap();
    let bcrypt = Hash::bcrypt(BcryptConfig::new().cost(10)).unwrap();
    let scrypt = Hash::scrypt(ScryptConfig::new().log_n(14).r(8).p(1)).unwrap();
    for hasher in [&argon, &bcrypt, &scrypt] {
        assert!(Hash::is_hashed(&hasher.make("password123").await.unwrap()));
    }
    for plain in [
        "",
        "password123",
        "$2b$",
        "$argon2id$",
        "$2b$10$short",
        &"x".repeat(600),
    ] {
        assert!(!Hash::is_hashed(plain), "{plain:?}");
    }
}
