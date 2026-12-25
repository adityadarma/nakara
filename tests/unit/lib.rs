// Compiled as a child module to retain access to crate-private details.
#[test]
fn core_is_always_available() {
    let container = crate::core::Container::new();
    assert!(container.get::<u8>().is_none());
}

#[cfg(feature = "storage")]
#[test]
fn storage_is_available_through_the_facade() {
    use crate::storage::Storage;
    let _disk: &dyn Storage = &crate::storage::LocalStorage::new("storage/test");
}

#[cfg(feature = "mail")]
#[test]
fn mail_is_available_through_the_facade() {
    let _message = crate::mail::MailMessage::new("from@example.test", "to@example.test", "subject")
        .text("body");
}

#[cfg(feature = "crypt")]
#[test]
fn crypt_is_available_through_the_facade() {
    let _config = crate::crypt::CryptConfig::new();
}

#[cfg(feature = "events")]
#[test]
fn events_is_available_through_the_facade() {
    let _emitter = crate::events::Emitter::new();
}
