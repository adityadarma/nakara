// Compiled as a child module to retain access to crate-private details.
use super::*;

const KEY: &str = "this-is-a-test-application-key-with-32-bytes";

#[test]
fn encrypts_strings_bytes_and_fields_with_context() {
    let crypt =
        Crypt::from_config(&CryptConfig::new(), &nakara_core::ApplicationKey::new(KEY)).unwrap();
    let encrypted = crypt.encrypt_string("secret").unwrap();
    assert!(encrypted.starts_with("nakara:v1:app:"));
    assert_ne!(encrypted, "secret");
    assert_eq!(crypt.decrypt_string(&encrypted).unwrap(), "secret");
    assert_eq!(
        crypt.decrypt(&crypt.encrypt([0, 1, 255]).unwrap()).unwrap(),
        [0, 1, 255]
    );
    let value = vec!["secret".to_owned(), "field".to_owned()];
    let field = crypt.encrypt_value(&value, b"users.private_notes").unwrap();
    assert_eq!(
        crypt
            .decrypt_value::<Vec<String>>(&field, b"users.private_notes")
            .unwrap(),
        value
    );
    assert_eq!(
        crypt
            .decrypt_value::<Vec<String>>(&field, b"users.other")
            .unwrap_err()
            .kind(),
        CryptErrorKind::Decryption
    );
}

#[test]
fn rejects_tampering_and_app_key_changes() {
    let crypt =
        Crypt::from_config(&CryptConfig::new(), &nakara_core::ApplicationKey::new(KEY)).unwrap();
    let fresh = crypt.encrypt_string("fresh").unwrap();
    let tampered = fresh.replacen("app", "other", 1);
    assert_eq!(
        crypt.decrypt_string(&tampered).unwrap_err().kind(),
        CryptErrorKind::Decryption
    );
    let changed = Crypt::from_config(
        &CryptConfig::new(),
        &nakara_core::ApplicationKey::new("another-test-application-key-with-32-bytes"),
    )
    .unwrap();
    assert_eq!(
        changed.decrypt_string(&fresh).unwrap_err().kind(),
        CryptErrorKind::Decryption
    );
    assert_eq!(
        crypt.decrypt_string("bad").unwrap_err().kind(),
        CryptErrorKind::MalformedCiphertext
    );
}

#[test]
fn failures_never_expose_secret_material() {
    let crypt =
        Crypt::from_config(&CryptConfig::new(), &nakara_core::ApplicationKey::new(KEY)).unwrap();
    let error = crypt.decrypt_string("nakara:v1:app:bad:bad").unwrap_err();
    assert!(!error.to_string().contains(KEY));
    assert!(!error.to_string().contains("bad"));
}
