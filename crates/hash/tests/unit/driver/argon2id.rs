// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::Hash;

#[tokio::test]
async fn make_check_and_detect_cost_change() {
    let hash = Hash::argon2id(Argon2idConfig::default()).unwrap();
    let encoded = hash.make("password123").await.unwrap();
    assert!(encoded.starts_with("$argon2id$v=19$"));
    assert!(hash.check("password123", &encoded).await);
    assert!(!hash.check("wrong", &encoded).await);
    assert!(!hash.check("password123", "not-a-hash").await);
    assert!(!hash.needs_rehash(&encoded));
    let stronger = Argon2idConfig::new().iterations(Argon2idConfig::DEFAULT_ITERATIONS + 1);
    let upgraded = Hash::argon2id(stronger).unwrap();
    assert!(upgraded.check("password123", &encoded).await);
    assert!(upgraded.needs_rehash(&encoded));
    assert!(hash.needs_rehash("invalid"));
}

#[test]
fn invalid_costs_are_rejected() {
    assert!(Hash::argon2id(Argon2idConfig::new().memory_kib(u32::MAX)).is_err());
}
