// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::Hash;

#[tokio::test]
async fn make_check_and_rehash() {
    let config = ScryptConfig::new().log_n(14).r(8).p(1);
    let hash = Hash::scrypt(config.clone()).unwrap();
    let encoded = hash.make("password123").await.unwrap();
    assert!(encoded.starts_with("$scrypt$"));
    assert!(hash.check("password123", &encoded).await);
    assert!(!hash.check("wrong", &encoded).await);
    assert!(!hash.needs_rehash(&encoded));
    assert!(
        Hash::scrypt(config.log_n(15))
            .unwrap()
            .needs_rehash(&encoded)
    );
}

#[test]
fn reject_unsafe_cost() {
    assert!(Scrypt::new(ScryptConfig::new().log_n(25)).is_err());
}
