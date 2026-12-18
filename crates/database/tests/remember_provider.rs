#![cfg(feature = "authentication")]

extern crate nakara_database as nakara;

use nakara_authentication::{Authenticatable, DatabaseProviderConfig, UserProvider};
use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, DatabaseUserProvider, Model, connect_pool,
};
use nakara_hash::{Hash, HashConfig};

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "members", inputs = "prefixed")]
struct Member {
    id: i64,
    email: String,
    password: String,
    remember_token: Option<String>,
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
            "CREATE TABLE members (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL, password TEXT NOT NULL, remember_token VARCHAR(64) NULL)",
        )
        .await
        .unwrap();
    database
        .execute_trusted(
            "INSERT INTO members (email, password) VALUES ('a@example.com', 'x'), ('b@example.com', 'x')",
        )
        .await
        .unwrap();
    database
}

fn provider(config: DatabaseProviderConfig) -> DatabaseUserProvider<Member> {
    DatabaseUserProvider::new(
        config.table("members"),
        Hash::from_config(&HashConfig::new()).unwrap(),
    )
}

#[tokio::test]
async fn stores_reads_replaces_and_clears_one_token_per_user() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let provider =
                provider(DatabaseProviderConfig::new().remember_column("remember_token"));
            assert!(provider.supports_remember());
            assert_eq!(provider.remember_token(1).await.unwrap(), None);

            let first = "a".repeat(64);
            provider
                .set_remember_token(1, Some(first.clone()))
                .await
                .unwrap();
            assert_eq!(provider.remember_token(1).await.unwrap(), Some(first));
            assert_eq!(
                provider.remember_token(2).await.unwrap(),
                None,
                "other users are untouched"
            );

            let second = "b".repeat(64);
            provider
                .set_remember_token(1, Some(second.clone()))
                .await
                .unwrap();
            assert_eq!(provider.remember_token(1).await.unwrap(), Some(second));

            provider.set_remember_token(1, None).await.unwrap();
            assert_eq!(provider.remember_token(1).await.unwrap(), None);
            assert_eq!(provider.remember_token(99).await.unwrap(), None);
        })
        .await;
}

#[tokio::test]
async fn remember_is_off_without_a_column() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let provider = provider(DatabaseProviderConfig::new());
            assert!(!provider.supports_remember());
            assert_eq!(provider.remember_token(1).await.unwrap(), None);
            let error = provider.set_remember_token(1, Some("c".repeat(64))).await;
            assert!(error.is_err());
        })
        .await;
}
