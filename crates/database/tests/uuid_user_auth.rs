//! A user model whose primary key is a UUID or a ULID works end to end:
//! hashed password on create, credential check, lookup by id, and access
//! tokens stored with a text `user_id`.

#![cfg(all(feature = "authentication", feature = "hash"))]

extern crate nakara_database as nakara;

use nakara_authentication::{
    Authenticatable, CredentialStore, DatabaseProviderConfig, UserProvider,
};
use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, DatabaseUserProvider, Model, SqlCredentialStore,
    connect_pool, set_default_hash,
};
use nakara_hash::{Argon2idConfig, Hash};

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "uuid_users", primary_key_type = "uuid", inputs = "prefixed")]
struct UuidUser {
    id: uuid::Uuid,
    email: String,
    #[column(hashed)]
    password: String,
}

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "ulid_users", primary_key_type = "ulid", inputs = "prefixed")]
struct UlidUser {
    id: ulid::Ulid,
    email: String,
    #[column(hashed)]
    password: String,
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
    for sql in [
        "CREATE TABLE uuid_users (id VARCHAR(36) PRIMARY KEY, email TEXT NOT NULL, password TEXT NOT NULL)",
        "CREATE TABLE ulid_users (id VARCHAR(26) PRIMARY KEY, email TEXT NOT NULL, password TEXT NOT NULL)",
        "CREATE TABLE uuid_tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, hash VARCHAR(64) NOT NULL UNIQUE, user_id VARCHAR(36) NOT NULL, guard VARCHAR(16) NOT NULL, name VARCHAR(255) NOT NULL, abilities TEXT NOT NULL, last_used_at BIGINT NULL, expires_at BIGINT NULL)",
        "CREATE TABLE ulid_tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, hash VARCHAR(64) NOT NULL UNIQUE, user_id VARCHAR(26) NOT NULL, guard VARCHAR(16) NOT NULL, name VARCHAR(255) NOT NULL, abilities TEXT NOT NULL, last_used_at BIGINT NULL, expires_at BIGINT NULL)",
    ] {
        database.execute_trusted(sql).await.unwrap();
    }
    database
}

fn hasher() -> Hash {
    Hash::argon2id(Argon2idConfig::default()).unwrap()
}

#[tokio::test]
async fn uuid_primary_key_users_authenticate_and_hold_tokens() {
    let hash = hasher();
    set_default_hash(hash.clone());
    let database = database().await;
    database
        .clone()
        .scope(async {
            let user = UuidUser {
                id: uuid::Uuid::nil(),
                email: "ada@example.com".into(),
                password: "secret-password".into(),
            }
            .create()
            .await
            .unwrap();
            assert_eq!(user.id.get_version_num(), 7);
            assert!(user.password.starts_with("$argon2id$"));
            assert_eq!(user.auth_id(), user.id);

            let provider = DatabaseUserProvider::<UuidUser>::new(
                DatabaseProviderConfig::new().table("uuid_users"),
                hash,
            );
            let found = provider
                .verify_credentials("ada@example.com", "secret-password")
                .await
                .unwrap();
            assert_eq!(found.map(|found| found.id), Some(user.id));
            assert!(
                provider
                    .verify_credentials("ada@example.com", "wrong")
                    .await
                    .unwrap()
                    .is_none()
            );
            assert_eq!(
                provider.find_by_id(user.id).await.unwrap().map(|u| u.id),
                Some(user.id)
            );
            assert!(
                provider
                    .find_by_id(uuid::Uuid::now_v7())
                    .await
                    .unwrap()
                    .is_none()
            );

            let tokens: &dyn CredentialStore<uuid::Uuid> =
                &SqlCredentialStore::with_table("uuid_tokens");
            let digest = "a".repeat(64);
            tokens.create(&digest, user.id, "api", None).await.unwrap();
            assert_eq!(tokens.find(&digest, "api").await.unwrap(), Some(user.id));
        })
        .await;
}

#[tokio::test]
async fn ulid_primary_key_users_authenticate_and_hold_tokens() {
    let hash = hasher();
    set_default_hash(hash.clone());
    let database = database().await;
    database
        .clone()
        .scope(async {
            let user = UlidUser {
                id: ulid::Ulid::nil(),
                email: "lin@example.com".into(),
                password: "secret-password".into(),
            }
            .create()
            .await
            .unwrap();
            assert_ne!(user.id, ulid::Ulid::nil());
            assert!(user.password.starts_with("$argon2id$"));

            let provider = DatabaseUserProvider::<UlidUser>::new(
                DatabaseProviderConfig::new().table("ulid_users"),
                hash,
            );
            let found = provider
                .verify_credentials("lin@example.com", "secret-password")
                .await
                .unwrap();
            assert_eq!(found.map(|found| found.id), Some(user.id));
            assert_eq!(
                provider.find_by_id(user.id).await.unwrap().map(|u| u.id),
                Some(user.id)
            );

            let tokens: &dyn CredentialStore<ulid::Ulid> =
                &SqlCredentialStore::with_table("ulid_tokens");
            let digest = "b".repeat(64);
            tokens.create(&digest, user.id, "api", None).await.unwrap();
            assert_eq!(tokens.find(&digest, "api").await.unwrap(), Some(user.id));
        })
        .await;
}
