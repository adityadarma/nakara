//! `SqlCredentialStore` against SQLite in memory, or against a real server
//! when `NAKARA_TEST_SQL_URL` is set: a `postgres://` URL runs Postgres,
//! any other URL MySQL or MariaDB, for example
//! `mysql://root:secret@127.0.0.1:33306/nakara_test`.
#![cfg(feature = "authentication")]

use nakara_authentication::{CredentialStore, NewAccessToken};
use nakara_database::migration::{Migration, Migrator, SchemaBlueprint, SchemaOperation};
use nakara_database::{
    ConnectionConfig, Database, DatabaseDriver, SqlCredentialStore, TokenId, connect_pool,
};
use tokio::sync::OnceCell;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

const DEFAULT: &str = SqlCredentialStore::DEFAULT_TABLE;
const CREATE: &str = "auth_tokens_create";
const UUID: &str = "auth_tokens_uuid";
const ULID: &str = "auth_tokens_ulid";
const NAMED: &str = "auth_tokens_named";
const LIST: &str = "auth_tokens_list";
const REVOKE_ID: &str = "auth_tokens_revoke_id";
const FOREVER: &str = "auth_tokens_forever";
const REVOKE_ALL: &str = "auth_tokens_revoke_all";
const PRUNE: &str = "auth_tokens_prune";
const GUARD: &str = "auth_tokens_guard";
const TOKEN_UUID: &str = "auth_tokens_token_uuid";
const TOKEN_ULID: &str = "auth_tokens_token_ulid";

const TABLES: [(&str, &str); 13] = [
    ("20261210_000001_create_auth_access_tokens_table", DEFAULT),
    ("20261210_000002_create_auth_tokens_create_table", CREATE),
    ("20261210_000003_create_auth_tokens_uuid_table", UUID),
    ("20261210_000004_create_auth_tokens_named_table", NAMED),
    ("20261210_000005_create_auth_tokens_list_table", LIST),
    (
        "20261210_000006_create_auth_tokens_revoke_id_table",
        REVOKE_ID,
    ),
    ("20261210_000007_create_auth_tokens_forever_table", FOREVER),
    (
        "20261210_000008_create_auth_tokens_revoke_all_table",
        REVOKE_ALL,
    ),
    ("20261210_000009_create_auth_tokens_prune_table", PRUNE),
    ("20261210_000010_create_auth_tokens_ulid_table", ULID),
    ("20261210_000011_create_auth_tokens_guard_table", GUARD),
    (
        "20261210_000012_create_auth_tokens_token_uuid_table",
        TOKEN_UUID,
    ),
    (
        "20261210_000013_create_auth_tokens_token_ulid_table",
        TOKEN_ULID,
    ),
];

/// Same definition `make:access-token-table` generates, with a table and name
/// per test. The `UUID` and `ULID` tables keep their user ids as text; the
/// `TOKEN_UUID` and `TOKEN_ULID` tables keep their token ids as text.
struct CreateAccessTokens {
    name: &'static str,
    table: &'static str,
}

impl Migration for CreateAccessTokens {
    fn name(&self) -> &'static str {
        self.name
    }

    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        let tokens = self.table;
        schema.create(tokens, |table| {
            if tokens == TOKEN_UUID {
                table.uuid("id").primary_key();
            } else if tokens == TOKEN_ULID {
                table.ulid("id").primary_key();
            } else {
                table.id();
            }
            table.fixed_string("hash", 64).not_null().unique_key();
            if tokens == UUID {
                table.fixed_string("user_id", 36).not_null();
            } else if tokens == ULID {
                table.fixed_string("user_id", 26).not_null();
            } else {
                table.foreign_id("user_id");
            }
            table.fixed_string("guard", 16).not_null();
            table.string("name", 255).not_null();
            table.text("abilities").not_null();
            table.epoch_time("last_used_at").null();
            table.epoch_time("expires_at").null();
            table.index(&format!("idx_{tokens}_user_id"), "user_id");
            table.index(&format!("idx_{tokens}_expires_at"), "expires_at");
        })
    }

    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.drop_table(self.table)
    }
}

fn migrator() -> Migrator {
    let migrations = TABLES
        .into_iter()
        .map(|(name, table)| Box::new(CreateAccessTokens { name, table }) as Box<dyn Migration>)
        .collect();
    Migrator::new(migrations).unwrap()
}

fn server_url() -> Option<String> {
    std::env::var("NAKARA_TEST_SQL_URL").ok()
}

/// Tests share one server and one `schema_migrations` table, so the first test
/// creates every table through a single `Migrator`.
static SETUP: OnceCell<()> = OnceCell::const_new();

async fn connect(url: String) -> Database {
    let driver = if url.starts_with("postgres") {
        DatabaseDriver::Postgres
    } else {
        DatabaseDriver::Mariadb
    };
    Database::new(
        connect_pool(&ConnectionConfig::new(driver).url(url).max_connections(4))
            .await
            .unwrap(),
    )
}

async fn prepare_server(url: String) {
    let database = connect(url).await;
    for (_, table) in TABLES {
        database
            .execute_trusted(&format!("DROP TABLE IF EXISTS {table}"))
            .await
            .unwrap();
    }
    let _ = database
        .execute_trusted("DELETE FROM schema_migrations WHERE name LIKE '20261210_%'")
        .await;
    migrator().up(&database).await.unwrap();
}

async fn database() -> Database {
    if let Some(url) = server_url() {
        SETUP.get_or_init(|| prepare_server(url.clone())).await;
        return connect(url).await;
    }
    let database = Database::new(
        connect_pool(
            &ConnectionConfig::new(DatabaseDriver::Sqlite)
                .url("sqlite::memory:")
                .max_connections(1),
        )
        .await
        .unwrap(),
    );
    migrator().up(&database).await.unwrap();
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
            let store: &Store = &SqlCredentialStore::with_table(DEFAULT);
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
            let store: &Store = &SqlCredentialStore::with_table(CREATE);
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
            let store: &dyn CredentialStore<uuid::Uuid> = &SqlCredentialStore::with_table(UUID);
            let id = uuid::Uuid::new_v4();
            let hash = "c".repeat(64);
            store
                .create(&hash, id, "api", Some(now() + 60))
                .await
                .unwrap();
            assert_eq!(store.find(&hash, "api").await.unwrap(), Some(id));
        })
        .await;
}

#[tokio::test]
async fn reads_ulid_user_ids() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &dyn CredentialStore<ulid::Ulid> = &SqlCredentialStore::with_table(ULID);
            let id = ulid::Ulid::new();
            let hash = "e".repeat(64);
            store
                .create(&hash, id, "api", Some(now() + 60))
                .await
                .unwrap();
            assert_eq!(store.find(&hash, "api").await.unwrap(), Some(id));
            assert_eq!(store.find(&"f".repeat(64), "api").await.unwrap(), None);
        })
        .await;
}

#[tokio::test]
async fn named_tokens_round_trip_abilities_and_last_use() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::with_table(NAMED);
            let abilities = vec!["read".to_owned(), "write".to_owned()];
            let hash = "d".repeat(64);
            let expires = now() + 600;
            let id = store
                .create_token(new_token(&hash, 3, "deploy", &abilities, Some(expires)))
                .await
                .unwrap();
            let token = store.find_token(&hash, "api").await.unwrap().unwrap();
            assert_eq!(
                (token.id.as_str(), token.user_id, token.name.as_str()),
                (id.as_str(), 3, "deploy")
            );
            assert_eq!(token.abilities, abilities);
            assert_eq!(
                (token.last_used_at, token.expires_at),
                (None, Some(expires))
            );
            assert!(token.can("read") && !token.can("admin"));

            store.touch(&id, 1234).await.unwrap();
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
            let store: &Store = &SqlCredentialStore::with_table(LIST);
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
            let store: &Store = &SqlCredentialStore::with_table(REVOKE_ID);
            let all = vec!["*".to_owned()];
            let id = store
                .create_token(new_token(&"5".repeat(64), 1, "one", &all, Some(now() + 60)))
                .await
                .unwrap();
            assert!(!store.revoke_by_id(2, "api", &id).await.unwrap());
            assert!(!store.revoke_by_id(1, "web", &id).await.unwrap());
            assert!(!store.revoke_by_id(1, "api", "not-a-number").await.unwrap());
            assert!(store.revoke_by_id(1, "api", &id).await.unwrap());
            assert!(!store.revoke_by_id(1, "api", &id).await.unwrap());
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
            let store: &Store = &SqlCredentialStore::with_table(FOREVER);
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
            let store: &Store = &SqlCredentialStore::with_table(REVOKE_ALL);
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
            assert_eq!(store.revoke_all(1, "api", Some(&keep)).await.unwrap(), 1);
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
            let store: &Store = &SqlCredentialStore::with_table(PRUNE);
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

/// The `guard` column is `CHAR(16)`; the longest valid guard name must fit on
/// every server, including the strict ones that reject longer values.
#[tokio::test]
async fn stores_the_longest_valid_guard_name() {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store: &Store = &SqlCredentialStore::with_table(GUARD);
            let guard = "abcdefghijklmnop";
            assert_eq!(guard.len(), 16);
            let hash = "9".repeat(64);
            store
                .create(&hash, 3, guard, Some(now() + 60))
                .await
                .unwrap();
            assert_eq!(store.find(&hash, guard).await.unwrap(), Some(3));
            assert_eq!(store.find(&hash, "abcdefghijklmno").await.unwrap(), None);
        })
        .await;
}

/// A UUID or ULID token id is made by the store, read back as text, and
/// works for touch, list, revoke by id, and revoke all.
async fn text_token_ids(table: &str, token_id: TokenId, valid: fn(&str) -> bool) {
    let database = database().await;
    database
        .clone()
        .scope(async {
            let store = SqlCredentialStore::with_table(table).token_id(token_id);
            let store: &Store = &store;
            let all = vec!["*".to_owned()];
            let later = Some(now() + 60);
            let first = store
                .create_token(new_token(&"c1".repeat(32), 1, "first", &all, later))
                .await
                .unwrap();
            let second = store
                .create_token(new_token(&"c2".repeat(32), 1, "second", &all, later))
                .await
                .unwrap();
            assert!(valid(&first) && valid(&second), "{first} {second}");
            assert_ne!(first, second);

            let found = store
                .find_token(&"c1".repeat(32), "api")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(found.id, first);
            store.touch(&first, 99).await.unwrap();
            let found = store
                .find_token(&"c1".repeat(32), "api")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(found.last_used_at, Some(99));

            let listed = store.list(1, "api").await.unwrap();
            assert_eq!(listed.len(), 2);
            assert!(listed.iter().any(|token| token.id == first));

            assert!(!store.revoke_by_id(2, "api", &first).await.unwrap());
            assert!(!store.revoke_by_id(1, "api", "unknown").await.unwrap());
            assert!(store.revoke_by_id(1, "api", &first).await.unwrap());
            assert_eq!(store.revoke_all(1, "api", Some(&second)).await.unwrap(), 0);
            assert_eq!(store.revoke_all(1, "api", None).await.unwrap(), 1);
            assert!(store.list(1, "api").await.unwrap().is_empty());
        })
        .await;
}

#[tokio::test]
async fn uuid_token_ids_are_made_by_the_store() {
    text_token_ids(TOKEN_UUID, TokenId::Uuid, |id| {
        id.len() == 36 && id.parse::<uuid::Uuid>().is_ok()
    })
    .await;
}

#[tokio::test]
async fn ulid_token_ids_are_made_by_the_store() {
    text_token_ids(TOKEN_ULID, TokenId::Ulid, |id| {
        id.len() == 26 && id.parse::<ulid::Ulid>().is_ok()
    })
    .await;
}

/// The docs example: an extra nullable column, filled after `issue` by id.
#[tokio::test]
async fn extra_columns_are_ignored_and_can_be_filled_by_id() {
    use nakara_database::{Conditions, Db};

    // Raw SQLite DDL; the server runs cover the store itself.
    if server_url().is_some() {
        return;
    }
    let database = database().await;
    database
        .clone()
        .scope(async {
            let table = "auth_tokens_extra";
            Db::connection()
                .unwrap()
                .execute_trusted(&format!("DROP TABLE IF EXISTS {table}"))
                .await
                .unwrap();
            Db::connection()
                .unwrap()
                .execute_trusted(&format!(
                    "CREATE TABLE {table} (id INTEGER PRIMARY KEY AUTOINCREMENT, \
                     hash VARCHAR(64) NOT NULL UNIQUE, user_id BIGINT NOT NULL, \
                     guard VARCHAR(16) NOT NULL, name VARCHAR(255) NOT NULL, \
                     abilities TEXT NOT NULL, last_used_at BIGINT NULL, \
                     expires_at BIGINT NULL, device VARCHAR(255) NULL)"
                ))
                .await
                .unwrap();
            let store: &Store = &SqlCredentialStore::with_table(table);
            let all = vec!["*".to_owned()];
            let id = store
                .create_token(new_token(&"d1".repeat(32), 1, "mobile", &all, None))
                .await
                .unwrap();
            Db::update(table)
                .unwrap()
                .set("device", "iPhone 15")
                .unwrap()
                .where_eq("id", id.parse::<i64>().unwrap())
                .unwrap()
                .execute()
                .await
                .unwrap();
            let token = store
                .find_token(&"d1".repeat(32), "api")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(token.id, id);
            let row = Db::table(table)
                .unwrap()
                .where_eq("id", id.parse::<i64>().unwrap())
                .unwrap()
                .first()
                .await
                .unwrap()
                .unwrap();
            assert_eq!(row.try_get_text("device").unwrap(), "iPhone 15");
        })
        .await;
}
