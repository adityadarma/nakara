//! `#[column(hashed)]`: plain text is hashed with the default hasher on
//! create and update; an encoded hash is stored as is.

#![cfg(feature = "hash")]

extern crate nakara_database as nakara;

use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, Model, Original, connect_pool, set_default_hash,
};
use nakara_hash::{Argon2idConfig, Hash};

#[derive(Clone, Debug, PartialEq, Model)]
#[model(table = "it_hashed_users")]
struct User {
    id: i64,
    email: String,
    #[column(hashed)]
    password: String,
    #[column(hashed)]
    pin: Option<String>,
    #[column(original)]
    original: Original,
}

fn user(email: &str, password: &str) -> User {
    User {
        id: 0,
        email: email.into(),
        password: password.into(),
        pin: None,
        original: Original::default(),
    }
}

async fn database() -> Database {
    let database = Database::new(
        connect_pool(
            &ConnectionConfig::new(DatabaseDriver::Sqlite)
                .url("sqlite::memory:")
                .max_connections(1),
        )
        .await
        .unwrap(),
    );
    database
        .execute_trusted(
            "CREATE TABLE it_hashed_users (id INTEGER PRIMARY KEY AUTOINCREMENT, \
             email TEXT NOT NULL, password TEXT NOT NULL, pin TEXT NULL)",
        )
        .await
        .unwrap();
    database
}

#[tokio::test]
async fn hashes_on_create_and_update_and_keeps_existing_hashes() {
    let hasher = Hash::argon2id(Argon2idConfig::default()).unwrap();
    set_default_hash(hasher.clone());
    let database = database().await;

    // Create hashes the plain text, in the row and in the model.
    let mut ada = user("ada@example.com", "secret-password");
    ada.pin = Some("1234".into());
    ada.save_on(&database).await.unwrap();
    assert!(ada.password.starts_with("$argon2id$"), "{}", ada.password);
    let pin = ada.pin.clone().unwrap();
    assert!(Hash::is_hashed(&pin));
    let stored = User::query_on(&database)
        .unwrap()
        .find(ada.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.password, ada.password);
    assert!(hasher.check("secret-password", &stored.password).await);
    assert!(hasher.check("1234", &stored.pin.clone().unwrap()).await);

    // Saving again with an unchanged hash does not hash it twice.
    let before = ada.password.clone();
    ada.email = "ada@new.example".into();
    ada.save_on(&database).await.unwrap();
    assert_eq!(ada.password, before);

    // Assigning new plain text hashes it on the next save.
    ada.password = "another-password".into();
    ada.save_on(&database).await.unwrap();
    assert_ne!(ada.password, before);
    assert!(hasher.check("another-password", &ada.password).await);
    assert!(!hasher.check("secret-password", &ada.password).await);

    // An already encoded hash is stored as given.
    let existing = hasher.make("imported").await.unwrap();
    let imported = user("imported@example.com", &existing)
        .create_on(&database)
        .await
        .unwrap();
    assert_eq!(imported.password, existing);

    // A `None` optional column stays `NULL`.
    let plain = user("none@example.com", "password-123")
        .create_on(&database)
        .await
        .unwrap();
    assert_eq!(plain.pin, None);

    // `create_many` hashes each model.
    let many = User::create_many_on(
        &database,
        vec![
            user("a@example.com", "aaaaaaaa"),
            user("b@example.com", "bbbbbbbb"),
        ],
    )
    .await
    .unwrap();
    assert!(hasher.check("aaaaaaaa", &many[0].password).await);
    assert!(hasher.check("bbbbbbbb", &many[1].password).await);
}

#[tokio::test]
async fn insert_many_refuses_plain_text_in_a_hashed_column() {
    let error = User::insert_many([user("raw@example.com", "plain-text")])
        .map(|_| ())
        .unwrap_err();
    assert!(error.to_string().contains("insert_many"), "{error}");

    let encoded = Hash::argon2id(Argon2idConfig::default())
        .unwrap()
        .make("ready")
        .await
        .unwrap();
    assert!(User::insert_many([user("ok@example.com", &encoded)]).is_ok());
}
