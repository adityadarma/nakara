#![cfg(feature = "authentication")]

use nakara_authentication::{CredentialStore, NewAccessToken};
use nakara_database::migration::{Migration, Migrator, SchemaBlueprint, SchemaOperation};
use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, SqlCredentialStore, connect_pool,
};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Same definition `make:access-token-table` generates.
struct CreateAccessTokens;

impl Migration for CreateAccessTokens {
    fn name(&self) -> &'static str {
        "20261210_000001_create_auth_access_tokens_table"
    }

    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.create("auth_access_tokens", |table| {
            table.id();
            table.fixed_string("hash", 64).not_null().unique_key();
            table.foreign_id("user_id");
            table.fixed_string("guard", 16).not_null();
            table.string("name", 255).not_null();
            table.text("abilities").not_null();
            table.epoch_time("last_used_at").null();
            table.epoch_time("expires_at").null();
            table.index("idx_auth_access_tokens_user_id", "user_id");
            table.index("idx_auth_access_tokens_expires_at", "expires_at");
        })
    }

    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.drop_table("auth_access_tokens")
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
    Migrator::new(vec![Box::new(CreateAccessTokens)])
        .unwrap()
        .up(&database)
        .await
        .unwrap();
    database
}

fn new_token<'a>(
    hash: &'a str,
    user_id: i64,
    name: &'a str,
    abilities: &'a [String],
    expires_at: Option<i64>,
) -> NewAccessToken<'a, i64> {
    NewAccessToken {
        hash,
        user_id,
        kind: "api",
        name,
        abilities,
        expires_at,
    }
}

type Store = dyn CredentialStore<i64>;

#[tokio::test]
async fn plain_methods_find_live_tokens_per_guard_and_revoke() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let hash = "a".repeat(64);
            store
                .create(&hash, 7, "api", Some(now() + 60))
                .await
                .unwrap();
            assert_eq!(store.find(&hash, "api").await.unwrap(), Some(7));
            assert_eq!(store.find(&hash, "web").await.unwrap(), None);

            let expired = "b".repeat(64);
            store
                .create(&expired, 7, "api", Some(now() - 1))
                .await
                .unwrap();
            assert_eq!(store.find(&expired, "api").await.unwrap(), None);

            store.revoke(&hash, "api").await.unwrap();
            assert_eq!(store.find(&hash, "api").await.unwrap(), None);
        })
        .await;
}

#[tokio::test]
async fn plain_create_stores_a_full_access_token_named_login() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let hash = "e".repeat(64);
            store
                .create(&hash, 4, "api", Some(now() + 60))
                .await
                .unwrap();
            let token = store.find_token(&hash, "api").await.unwrap().unwrap();
            assert_eq!((token.user_id, token.name.as_str()), (4, "login"));
            assert!(token.can("anything"));
        })
        .await;
}

#[tokio::test]
async fn reads_uuid_user_ids() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            database
                .execute_trusted(
                    "CREATE TABLE uuid_tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, hash CHAR(64) NOT NULL UNIQUE, user_id CHAR(36) NOT NULL, guard CHAR(16) NOT NULL, name VARCHAR(255) NOT NULL, abilities TEXT NOT NULL, last_used_at BIGINT NULL, expires_at BIGINT NULL)",
                )
                .await
                .unwrap();
            let store: &dyn CredentialStore<uuid::Uuid> = &SqlCredentialStore::with_table("uuid_tokens");
            let id = uuid::Uuid::new_v4();
            let hash = "c".repeat(64);
            store.create(&hash, id, "api", Some(now() + 60)).await.unwrap();
            assert_eq!(store.find(&hash, "api").await.unwrap(), Some(id));
        })
        .await;
}

#[tokio::test]
async fn named_tokens_round_trip_abilities_and_last_use() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let abilities = vec!["read".to_owned(), "write".to_owned()];
            let hash = "d".repeat(64);
            let expires = now() + 600;
            let id = store
                .create_token(new_token(&hash, 3, "deploy", &abilities, Some(expires)))
                .await
                .unwrap();
            let token = store.find_token(&hash, "api").await.unwrap().unwrap();
            assert_eq!(
                (token.id, token.user_id, token.name.as_str()),
                (id, 3, "deploy")
            );
            assert_eq!(token.abilities, abilities);
            assert_eq!(
                (token.last_used_at, token.expires_at),
                (None, Some(expires))
            );
            assert!(token.can("read") && !token.can("admin"));

            store.touch(id, 1234).await.unwrap();
            let touched = store.find_token(&hash, "api").await.unwrap().unwrap();
            assert_eq!(touched.last_used_at, Some(1234));
            assert!(store.find_token(&hash, "web").await.unwrap().is_none());
        })
        .await;
}

#[tokio::test]
async fn lists_live_tokens_of_one_user_newest_first() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let all = vec!["*".to_owned()];
            let later = now() + 60;
            for (hash, user, name, expires) in [
                ("1", 1, "first", Some(later)),
                ("2", 1, "second", Some(later)),
                ("3", 1, "expired", Some(now() - 1)),
                ("4", 2, "someone else", Some(later)),
                ("6", 1, "forever", None),
            ] {
                store
                    .create_token(new_token(&hash.repeat(64), user, name, &all, expires))
                    .await
                    .unwrap();
            }
            let listed = store.list(1, "api").await.unwrap();
            let names: Vec<_> = listed.iter().map(|token| token.name.as_str()).collect();
            assert_eq!(names, ["forever", "second", "first"]);
        })
        .await;
}

#[tokio::test]
async fn revokes_by_id_only_for_the_owner_and_guard() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let all = vec!["*".to_owned()];
            let id = store
                .create_token(new_token(&"5".repeat(64), 1, "one", &all, Some(now() + 60)))
                .await
                .unwrap();
            assert!(!store.revoke_by_id(2, "api", id).await.unwrap());
            assert!(!store.revoke_by_id(1, "web", id).await.unwrap());
            assert!(store.revoke_by_id(1, "api", id).await.unwrap());
            assert!(!store.revoke_by_id(1, "api", id).await.unwrap());
            assert!(store.list(1, "api").await.unwrap().is_empty());
        })
        .await;
}

#[tokio::test]
async fn tokens_without_expiry_stay_live_and_are_never_pruned() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let all = vec!["*".to_owned()];
            let hash = "7".repeat(64);
            store
                .create_token(new_token(&hash, 1, "forever", &all, None))
                .await
                .unwrap();
            let token = store.find_token(&hash, "api").await.unwrap().unwrap();
            assert_eq!(token.expires_at, None);
            assert_eq!(store.find(&hash, "api").await.unwrap(), Some(1));
            assert_eq!(store.prune(now() + 1_000_000).await.unwrap(), 0);
            assert!(store.find(&hash, "api").await.unwrap().is_some());
        })
        .await;
}

#[tokio::test]
async fn revoke_all_keeps_other_users_guards_and_the_excepted_token() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let all = vec!["*".to_owned()];
            let later = Some(now() + 60);
            let keep = store
                .create_token(new_token(&"8".repeat(64), 1, "keep", &all, later))
                .await
                .unwrap();
            store
                .create_token(new_token(&"9".repeat(64), 1, "drop", &all, later))
                .await
                .unwrap();
            store
                .create_token(new_token(&"0".repeat(64), 2, "other user", &all, later))
                .await
                .unwrap();
            assert_eq!(store.revoke_all(1, "api", Some(keep)).await.unwrap(), 1);
            let left = store.list(1, "api").await.unwrap();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].id, keep);
            assert_eq!(store.list(2, "api").await.unwrap().len(), 1);
            assert_eq!(store.revoke_all(1, "api", None).await.unwrap(), 1);
            assert!(store.list(1, "api").await.unwrap().is_empty());
            assert_eq!(store.list(2, "api").await.unwrap().len(), 1);
        })
        .await;
}

#[tokio::test]
async fn prune_removes_only_expired_rows() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::new();
            let all = vec!["*".to_owned()];
            for (hash, expires) in [
                ("a1", Some(now() - 10)),
                ("a2", Some(now() - 5)),
                ("a3", Some(now() + 600)),
                ("a4", None),
            ] {
                store
                    .create_token(new_token(&hash.repeat(32), 1, hash, &all, expires))
                    .await
                    .unwrap();
            }
            assert_eq!(store.prune(now()).await.unwrap(), 2);
            let names: Vec<_> = store
                .list(1, "api")
                .await
                .unwrap()
                .into_iter()
                .map(|token| token.name)
                .collect();
            assert_eq!(names, ["a4", "a3"]);
        })
        .await;
}
