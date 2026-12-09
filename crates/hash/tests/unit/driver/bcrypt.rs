// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::Hash;

#[tokio::test]
async fn make_check_and_rehash() {
    let hash = Hash::bcrypt(BcryptConfig::new().cost(10)).unwrap();
    let encoded = hash.make("password123").await.unwrap();
    assert!(encoded.starts_with("$2b$10$"));
    assert!(hash.check("password123", &encoded).await);
    assert!(!hash.check("wrong", &encoded).await);
    assert!(!hash.check("x".repeat(73), &encoded).await);
    let boundary = hash.make("x".repeat(72)).await.unwrap();
    assert!(hash.check("x".repeat(72), boundary).await);
    assert!(!hash.needs_rehash(&encoded));
    assert!(
        Hash::bcrypt(BcryptConfig::new().cost(11))
            .unwrap()
            .needs_rehash(&encoded)
    );
    assert!(hash.make("x".repeat(73)).await.is_err());
}

#[test]
fn reject_unsafe_cost() {
    assert!(Bcrypt::new(BcryptConfig::new().cost(4)).is_err());
    assert!(Bcrypt::new(BcryptConfig::new().cost(31)).is_err());
    assert!(!Bcrypt::new(BcryptConfig::default()).unwrap().check(
        "password",
        "$2b$31$01234567890123456789012345678901234567890123456789012"
    ));
}
